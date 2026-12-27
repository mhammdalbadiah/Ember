//! Player state and input handling.
//!
//! [`App`] never does I/O. Input and engine events update the state and queue
//! [`Effect`]s, which the event loop carries out. That keeps every key press
//! instant and makes the behaviour testable without a terminal.

mod pages;
mod videos;

pub use pages::{Library, List, Listening, Page};
pub use videos::VideoJob;

use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::Arc,
    time::{Duration, Instant},
};

use crossterm::event::{
    Event as TermEvent, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent,
    MouseEventKind,
};
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect, Size},
};
use ratatui_image::protocol::Protocol;

use super::{
    actions::{self, Action},
    bindings,
    cipher::Settle,
    color::Rgb,
    input::Input,
    keymap,
    look::Look,
    lyrics::Lyrics,
    media::{self, Cover, Loaded, Picture},
    playback::{PlayStatus, Playback},
    spectrum::{BarsSource, Heard, Motion},
    spin::Spin,
    theme::{self, AccentFade, DEFAULT_ACCENT, Theme},
};
use crate::{
    config::{DASHBOARD_URL, is_valid_client_id, redirect_uri},
    engine::{
        CatalogItem, CatalogKind, Command, ConnectionState, DeviceInfo, Event, PlaybackUpdate,
        TrackInfo, volume,
    },
    history::{Listen, Range},
    spotify::SpotifyLink,
};
use pages::Listings;
use videos::VideoState;

const SEEK_STEP_MS: i64 = 5_000;
const SEEK_BIG_STEP_MS: i64 = 15_000;
const VOLUME_STEP: u8 = 5;
const SEARCH_DEBOUNCE: Duration = Duration::from_millis(280);
const NOTICE_TIME: Duration = Duration::from_secs(4);
const CACHE_SIZE: usize = 24;
/// "Previous" this far into a song starts it over, as in Spotify.
const RESTART_AFTER_MS: u32 = 3_000;
/// `[` this far into a lyric line starts the line over.
const LINE_AGAIN_MS: u32 = 1_500;
/// Songs remembered for an instant "previous".
const HISTORY_SIZE: usize = 30;
/// A new theme's layout fades in over this long…
const LOOK_FADE: Duration = Duration::from_millis(480);
/// …and a new song's words over this long.
const SONG_FADE: Duration = Duration::from_millis(420);
/// How long the current lyric line takes to glide into place.
pub const LYRIC_GLIDE: Duration = Duration::from_millis(320);
/// Toasts fade in over this long and out over `NOTICE_FADE_OUT`.
pub const NOTICE_FADE_IN: Duration = Duration::from_millis(160);
pub const NOTICE_FADE_OUT: Duration = Duration::from_millis(320);
/// The sleep timer's steps, in minutes; after the last comes "end of song".
const SLEEP_STEPS: [u64; 5] = [15, 30, 45, 60, 90];
/// The most often a playing screen with nothing animating redraws. Between
/// these, it wakes exactly when the clock, the progress bar or the lyrics
/// change.
const IDLE_FRAME: Duration = Duration::from_millis(250);
/// Lyrics are shown this far ahead, so a line appears as it's sung.
pub const LYRIC_LEAD_MS: u32 = 250;
/// Between frames while letters shuffle into place.
const SHUFFLE_FRAME_MS: u32 = 60;
/// Rows the mouse wheel moves by on a page.
const SCROLL_ROWS: usize = 3;
/// How long the cover cross-fade takes.
pub const COVER_FADE: Duration = Duration::from_millis(540);
/// Pop-ups fade in over the dimmed player...
pub const OVERLAY_OPEN: Duration = Duration::from_millis(170);
/// The letters of a pop-up's heading settle over this long.
pub const HEADING_SETTLES: Duration = Duration::from_millis(480);
/// ...and out a little quicker.
pub const OVERLAY_CLOSE: Duration = Duration::from_millis(130);
/// The highlighted row in a list glides to the next one.
pub const HIGHLIGHT_GLIDE: Duration = Duration::from_millis(110);
/// Lyrics and the queue cross-fade when switching.
pub const PANEL_FADE: Duration = Duration::from_millis(240);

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
    SaveVideos(bool),
    /// The lists last played from Ember, for the home screen.
    SaveRecents(Vec<CatalogItem>),
    /// Add songs to the listening history.
    SaveListens(Vec<Listen>),
    /// Remember that this version's "what's new" was shown.
    MarkWelcomed,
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
    /// The command palette: everything the player can do, searchable.
    Palette {
        input: Input,
        selected: usize,
    },
    /// What's new, shown once after an update.
    Welcome,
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
    pub since: Instant,
    pub until: Instant,
}

impl Notice {
    /// How visible the toast is, 0 to 1, as it fades in and out.
    pub fn opacity(&self, now: Instant) -> f32 {
        let shown =
            now.saturating_duration_since(self.since).as_secs_f32() / NOTICE_FADE_IN.as_secs_f32();
        let left =
            self.until.saturating_duration_since(now).as_secs_f32() / NOTICE_FADE_OUT.as_secs_f32();
        shown.min(left).clamp(0.0, 1.0)
    }

    fn fading(&self, now: Instant) -> bool {
        self.opacity(now) < 1.0
    }
}

/// When the sleep timer pauses playback.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SleepTimer {
    At {
        until: Instant,
        minutes: u64,
    },
    /// When this song ends.
    EndOf(String),
}

/// The lyric line being sung, and the one before it while it glides away.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LyricCursor {
    pub current: Option<usize>,
    pub previous: Option<usize>,
    pub since: Option<Instant>,
}

impl LyricCursor {
    /// How far the glide to the current line is, 0 to 1 (1 when settled).
    pub fn progress(&self, now: Instant) -> f32 {
        self.since.map_or(1.0, |since| {
            (now.saturating_duration_since(since).as_secs_f32() / LYRIC_GLIDE.as_secs_f32())
                .min(1.0)
        })
    }

    /// Follow the line being sung.
    pub fn follow(&mut self, line: Option<usize>, now: Instant) {
        if line != self.current {
            // Big jumps (seeking) snap instead of sweeping across the song.
            let near = matches!((self.current, line), (Some(a), Some(b)) if a.abs_diff(b) <= 2);
            self.previous = if near { self.current } else { None };
            self.current = line;
            self.since = near.then_some(now);
        }
    }
}

/// A pop-up's entrance and exit.
#[derive(Debug, Clone, Default)]
pub struct OverlayMotion {
    /// When the open pop-up appeared.
    pub opened: Option<Instant>,
    /// The pop-up just closed, fading away, and when it closed.
    pub closing: Option<(Overlay, Instant)>,
}

impl OverlayMotion {
    /// How far the open pop-up's heading has settled out of shuffling
    /// letters, 0 to 1.
    pub fn heading_level(&self, now: Instant) -> f32 {
        self.opened.map_or(1.0, |at| {
            let t = now.saturating_duration_since(at).as_secs_f32();
            (t / HEADING_SETTLES.as_secs_f32()).min(1.0)
        })
    }

    /// How visible the open pop-up is, 0 to 1, eased.
    pub fn open_level(&self, now: Instant) -> f32 {
        let t = self.opened.map_or(1.0, |at| {
            now.saturating_duration_since(at).as_secs_f32() / OVERLAY_OPEN.as_secs_f32()
        });
        let t = t.clamp(0.0, 1.0);
        1.0 - (1.0 - t).powi(3)
    }

    /// How visible the closing pop-up still is, 0 to 1, eased.
    pub fn close_level(&self, now: Instant) -> f32 {
        let Some((_, at)) = &self.closing else {
            return 0.0;
        };
        let t = (now.saturating_duration_since(*at).as_secs_f32() / OVERLAY_CLOSE.as_secs_f32())
            .clamp(0.0, 1.0);
        (1.0 - t).powi(2)
    }

    fn is_animating(&self, now: Instant) -> bool {
        self.open_level(now) < 1.0 || self.heading_level(now) < 1.0 || self.close_level(now) > 0.0
    }
}

/// The highlighted row of a list, gliding from the last one.
#[derive(Debug, Clone, Copy, Default)]
pub struct Highlight {
    pub current: Option<usize>,
    pub previous: Option<usize>,
    pub since: Option<Instant>,
}

impl Highlight {
    /// Follow the selected row.
    pub fn follow(&mut self, selected: Option<usize>, now: Instant) {
        if selected != self.current {
            // A list opening (no row before) shows its highlight at once.
            self.previous = if selected.is_some() {
                self.current
            } else {
                None
            };
            self.since = self.previous.map(|_| now);
            self.current = selected;
        }
    }

    /// How highlighted row `i` is, 0 to 1.
    pub fn weight(&self, i: usize, now: Instant) -> f32 {
        let t = self.since.map_or(1.0, |at| {
            (now.saturating_duration_since(at).as_secs_f32() / HIGHLIGHT_GLIDE.as_secs_f32())
                .min(1.0)
        });
        let eased = 1.0 - (1.0 - t).powi(2);
        if Some(i) == self.current {
            eased
        } else if Some(i) == self.previous {
            1.0 - eased
        } else {
            0.0
        }
    }

    fn is_animating(&self, now: Instant) -> bool {
        self.since
            .is_some_and(|at| now.saturating_duration_since(at) < HIGHLIGHT_GLIDE)
    }
}

/// Clickable things on the player, recorded while drawing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    Like,
    Shuffle,
    Previous,
    PlayPause,
    Next,
    Repeat,
    /// The volume bar: the x where it starts.
    Volume,
    /// The lyrics or the queue.
    Panel(Panel),
    /// A row of the open page.
    Row(usize),
    /// A line of the lyrics: jump to it.
    Lyric(usize),
    /// A stretch of time on "Your listening".
    Range(Range),
    /// A list on the home screen.
    Recent(usize),
    /// Whatever this key does.
    Key(KeyCode),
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
    /// A cover on a page.
    Page,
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
/// Covers from pages kept beside those: small, and flicked through.
const PAGE_ART_CACHE: usize = 10;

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
    /// Buttons and their areas.
    pub controls: Vec<(Rect, Control)>,
    /// The cell size the cover should be encoded at.
    pub cover: Option<Size>,
    /// The cell size the song's video should be made at.
    pub video: Option<Size>,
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
    /// Why the playlists didn't load, shown in the library.
    pub playlists_error: Option<String>,
    playlists_at: Option<Instant>,
    /// The pages open over the player, the one on screen last.
    pub pages: Vec<Page>,
    /// When the open page appeared.
    pub page_since: Option<Instant>,
    /// When its selection last moved.
    page_moved: Option<Instant>,
    /// Pictures asked for by pages, so a missing one isn't asked for twice.
    page_art_asked: HashSet<String>,
    pub listings: Listings,
    /// The lists last played from Ember, newest first.
    pub recents: Vec<CatalogItem>,
    /// The listening history, oldest first.
    listens: Vec<Listen>,
    /// Whether the history is kept at all.
    pub history_on: bool,
    /// Listening today (ms) and days in a row, for the home screen.
    pub summary: (u64, u32),
    /// The song's looping video.
    video: Option<VideoState>,
    pub videos_on: bool,
    video_sign_in_shown: bool,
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
    /// Whether the current song is in Liked Songs, once known.
    pub liked: Option<bool>,
    pub sleep: Option<SleepTimer>,
    pub lyric_cursor: LyricCursor,
    /// Where the left button went down on the progress bar, while dragging.
    pub scrubbing: Option<u32>,
    /// The record last shown in Vinyl: it keeps turning while the next
    /// song's record is made.
    pub last_record: Option<ArtKey>,
    /// Wave's bars as they move.
    pub bars: Motion,
    pub bars_source: BarsSource,
    /// The computer's sound, while Ember listens to it.
    pub heard: Option<Arc<std::sync::Mutex<Heard>>>,
    /// Vinyl's record and Cassette's reels: spin up and coast down.
    pub spin: Spin,
    pub overlay_motion: OverlayMotion,
    /// How the letters of the open pop-up's heading look this frame.
    pub heading: Settle,
    /// The backdrop as it was before anything was drawn over it.
    pub scene: Option<Buffer>,
    pub highlight: Highlight,
    /// When the panel last switched between lyrics and the queue.
    pub panel_since: Option<Instant>,
    /// Show what's new once the player opens.
    pub welcome_pending: bool,
    liked_cache: HashMap<String, bool>,
    paint_background: bool,
    accent: AccentFade,
    /// The album's second tone, gliding with the accent.
    secondary: AccentFade,
    /// The colours of the song that plays, for when a page with colours of
    /// its own closes.
    song_colours: (Rgb, Rgb),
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
            playlists_error: None,
            playlists_at: None,
            pages: Vec::new(),
            page_since: None,
            page_moved: None,
            page_art_asked: HashSet::new(),
            listings: Listings::default(),
            recents: Vec::new(),
            listens: Vec::new(),
            history_on: true,
            summary: (0, 0),
            video: None,
            videos_on: true,
            video_sign_in_shown: false,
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
            liked: None,
            sleep: None,
            lyric_cursor: LyricCursor::default(),
            scrubbing: None,
            last_record: None,
            bars: Motion::default(),
            bars_source: BarsSource::Auto,
            heard: None,
            spin: Spin::default(),
            overlay_motion: OverlayMotion::default(),
            heading: Settle::DONE,
            scene: None,
            highlight: Highlight::default(),
            panel_since: None,
            welcome_pending: false,
            liked_cache: HashMap::new(),
            paint_background,
            accent: AccentFade::new(DEFAULT_ACCENT),
            secondary: AccentFade::new(theme::default_secondary(DEFAULT_ACCENT)),
            song_colours: (DEFAULT_ACCENT, theme::default_secondary(DEFAULT_ACCENT)),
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
            && self.pages.is_empty()
            && self.paint_background
            && self.in_player()
            && let Some(cover) = &self.cover
        {
            let middle = cover.cover.backdrop.at(0.5, 0.5);
            let target = cover.cover.accent.unwrap_or(DEFAULT_ACCENT);
            let mut theme = Theme::on(accent, theme::frosted(theme::glass_tint(middle, target)));
            theme.secondary = self.secondary.current(now);
            return theme;
        }
        let mut theme = Theme::new(accent, self.paint_background);
        theme.secondary = self.secondary.current(now);
        theme
    }

    pub fn take_effects(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.effects)
    }

    pub fn quitting(&self) -> bool {
        self.quitting
    }

    /// Whether Ember should listen to the computer's sound for Wave's bars.
    pub fn wants_to_listen(&self) -> bool {
        self.bars_source == BarsSource::Auto
            && self.look == Look::Wave
            && self.in_player()
            && self.playback.track.is_some()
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

    /// Glide to a new accent and second tone.
    fn set_colours(&mut self, accent: Rgb, secondary: Rgb, now: Instant) {
        self.song_colours = (accent, secondary);
        self.follow_colours(now);
    }

    /// Glide to the colours of what's on screen: an opened list's own, or
    /// the song's.
    fn follow_colours(&mut self, now: Instant) {
        let list = matches!(self.page(), Some(Page::List(_)))
            .then(|| self.page_art())
            .flatten()
            .and_then(|url| self.cover_cache.get(&url))
            .map(|c| (c.accent.unwrap_or(DEFAULT_ACCENT), c.secondary));
        let (accent, secondary) = list.unwrap_or(self.song_colours);
        self.accent.set(accent, now);
        self.secondary.set(secondary, now);
    }

    /// How far the panel's cross-fade is, 0 to 1, while it runs.
    pub fn panel_fade_level(&self, now: Instant) -> Option<f32> {
        let at = self.panel_since?;
        let t = now.saturating_duration_since(at).as_secs_f32() / PANEL_FADE.as_secs_f32();
        (t < 1.0).then_some(t)
    }

    /// Close the pop-up, letting it fade away.
    fn close_overlay(&mut self, now: Instant) {
        if let Some(overlay) = self.overlay.take() {
            // Sixel and iTerm2 covers draw over everything, so the pop-up
            // can't linger over them.
            if !self.cover_blocks_overlays {
                self.overlay_motion.closing = Some((overlay, now));
            }
        }
    }

    /// Keep pop-up and list motion in step with what's open. Called once
    /// a frame, before drawing.
    pub fn sync_motion(&mut self, now: Instant) {
        let open = self.overlay.is_some();
        match (open, self.overlay_motion.opened) {
            (true, None) => {
                // Opening over a pop-up that's still fading out: no second
                // entrance, it just takes over.
                let swap = self.overlay_motion.close_level(now) > 0.0;
                self.overlay_motion.opened = Some(if swap {
                    now.checked_sub(OVERLAY_OPEN).unwrap_or(now)
                } else {
                    now
                });
                self.overlay_motion.closing = None;
            }
            (false, Some(_)) => self.overlay_motion.opened = None,
            _ => {}
        }
        self.heading = Settle::new(
            self.overlay_motion.heading_level(now),
            self.shuffle_tick(now),
        );
        if self.overlay_motion.close_level(now) <= 0.0 {
            self.overlay_motion.closing = None;
        }
        let selected = match &self.overlay {
            Some(Overlay::Devices { selected }) => Some(*selected),
            Some(Overlay::Themes { selected, .. }) => Some(*selected),
            Some(Overlay::Palette { selected, .. }) => Some(*selected),
            Some(_) => None,
            None => self.page_selected(),
        };
        self.highlight.follow(selected, now);
    }

    /// When the loop should wake up next even without input.
    pub fn next_wake(&self, now: Instant) -> Option<Instant> {
        let frame = if self.is_animating(now) {
            Some(next_frame(self, now))
        } else {
            self.next_playback_change(now)
        };
        let search = match self.page() {
            Some(Page::Search(s)) => s.due,
            _ => None,
        };
        let picture = self.page_art_due();
        let notice = self.notice.as_ref().map(|n| {
            // Wake for the fade-out, then for the end.
            let fade = n.until.checked_sub(NOTICE_FADE_OUT).unwrap_or(n.until);
            if now < fade { fade } else { n.until }
        });
        let sleep = match &self.sleep {
            Some(SleepTimer::At { until, .. }) => {
                // Once a minute for the countdown in the header.
                let left = until.saturating_duration_since(now);
                let tick = Duration::from_millis((left.as_millis() % 60_000) as u64 + 1);
                Some((*until).min(now + tick))
            }
            _ => None,
        };
        [frame, search, picture, notice, sleep]
            .into_iter()
            .flatten()
            .min()
    }

    /// While a song plays and nothing else moves: the moment something on
    /// screen changes next (the clock's second, the next half-cell of the
    /// progress bar, the next lyric line), so every tick lands on time and
    /// nothing is drawn in between.
    fn next_playback_change(&self, now: Instant) -> Option<Instant> {
        if !self.playback.is_playing() || !self.in_player() {
            return None;
        }
        let track = self.playback.track.as_ref()?;
        let position = self.playback.position(now);
        if track.duration_ms > 0 && position >= track.duration_ms {
            return Some(now + IDLE_FRAME);
        }
        let mut wait = 1000 - position % 1000;
        if let Some(bar) = self.hits.progress
            && bar.width > 1
            && track.duration_ms > 0
        {
            let steps = u32::from(bar.width - 1) * 2;
            let step = (track.duration_ms / steps).max(1);
            // Steps are rounded, so they change half a step in.
            let into = (position + step / 2) % step;
            wait = wait.min(step - into);
        }
        if let (Lyrics::Synced(lines), Panel::Lyrics, true) =
            (&self.lyrics, self.panel, self.pages.is_empty())
        {
            let lead = position.saturating_add(LYRIC_LEAD_MS);
            if Lyrics::shuffling(lines, lead) {
                wait = wait.min(SHUFFLE_FRAME_MS);
            }
            // The next line, or the next word of this one.
            if let Some(at) = Lyrics::next_change(lines, lead) {
                wait = wait.min(at - lead);
            }
        }
        let wait = Duration::from_millis(u64::from(wait) + 1).min(IDLE_FRAME);
        Some(now + wait)
    }

    fn is_animating(&self, now: Instant) -> bool {
        let logo_visible =
            !self.in_player() || (self.playback.track.is_none() && self.pages.is_empty());
        // Playing animates only the themes with moving pictures; otherwise
        // the loop wakes exactly when something changes.
        let moving = self.shows_theme()
            && ((self.has_video() && self.playback.is_playing())
                || (self.look == Look::Wave
                    && self.playback.track.is_some()
                    && (self.playback.is_moving() || !self.bars.at_rest()))
                || (matches!(self.look, Look::Aurora | Look::Horizon)
                    && self.playback.is_playing())
                || (matches!(self.look, Look::Cassette | Look::Valley)
                    && self.spin.is_moving(now))
                || (self.look == Look::Vinyl
                    && self.spin.is_moving(now)
                    && self.logo_animated
                    && self.covers_enabled));
        (logo_visible && self.logo_animated)
            || moving
            || self.accent.is_animating(now)
            || self.cover.as_ref().is_some_and(|c| c.fading(now))
            || self.fade_in_level(now).is_some()
            || (self.pages.is_empty() && self.lyric_cursor.progress(now) < 1.0)
            || self
                .heading_since()
                .is_some_and(|at| now.saturating_duration_since(at) < HEADING_SETTLES)
            || (self.in_player() && self.playback.is_gliding(now))
            || self.overlay_motion.is_animating(now)
            || self.highlight.is_animating(now)
            || matches!(self.overlay, Some(Overlay::Welcome))
            || self.panel_fade_level(now).is_some()
            || self.notice.as_ref().is_some_and(|n| n.fading(now))
            || matches!(self.playback.status, PlayStatus::Loading)
            || matches!(
                self.connection,
                ConnectionState::Starting
                    | ConnectionState::Connecting
                    | ConnectionState::WaitingForBrowser { .. }
                    | ConnectionState::Reconnecting { .. }
            )
            || match self.page() {
                Some(Page::Search(s)) => s.loading,
                Some(Page::Library(_)) => {
                    self.playlists.is_none() && self.playlists_error.is_none()
                }
                Some(Page::List(l)) => self.listings.is_loading(&l.item.uri),
                _ => false,
            }
    }

    /// Whether the player's own theme is on screen, not a page.
    fn shows_theme(&self) -> bool {
        self.in_player() && self.pages.is_empty()
    }

    /// When the open page's heading started to settle.
    fn heading_since(&self) -> Option<Instant> {
        self.page_since.filter(|_| !self.pages.is_empty())
    }

    /// How the letters of the open page's heading look right now.
    pub fn page_settle(&self, now: Instant) -> Settle {
        let level = self.heading_since().map_or(1.0, |at| {
            now.saturating_duration_since(at).as_secs_f32() / HEADING_SETTLES.as_secs_f32()
        });
        Settle::new(level, self.shuffle_tick(now))
    }

    /// Timers: search debounce and notice expiry.
    pub fn on_tick(&mut self, now: Instant) {
        if let Some(Page::Search(search)) = self.pages.last_mut()
            && search.due.is_some_and(|due| due <= now)
        {
            search.due = None;
            let query = search.input.trimmed().to_owned();
            if !query.is_empty() && query != search.shown_query {
                search.loading = true;
                self.effects.push(Effect::Engine(Command::Search(query)));
            }
        }
        self.fetch_page_art(now);
        if self.notice.as_ref().is_some_and(|n| n.until <= now) {
            self.notice = None;
        }
        if let Some(SleepTimer::At { until, .. }) = self.sleep
            && until <= now
        {
            self.sleep_now(now);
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
                if let Some(Page::Search(search)) = self.pages.last_mut()
                    && search.input.trimmed() == query
                {
                    search.results = items;
                    search.shown_query = query;
                    search.selected = 0;
                    search.loading = false;
                    self.page_moved = Some(now);
                }
            }
            Event::Playlists(items) => {
                self.playlists_error = None;
                self.playlists = Some(items);
                self.playlists_at = Some(now);
                self.page_moved = Some(now);
            }
            Event::PlaylistsFailed(message) => {
                self.playlists_at = None;
                // Last time's playlists still work: a toast is enough.
                if self.playlists.is_some() {
                    self.error(message.clone(), now);
                }
                self.playlists_error = Some(message);
            }
            Event::Listing { offset, listing } => {
                self.on_listing(offset, listing, now);
                self.follow_colours(now);
            }
            Event::ListingFailed { uri, message } => self.on_listing_failed(uri, message, now),
            Event::Recent(listens) => self.on_recent(listens),
            Event::Video { uri, video } => self.on_video(&uri, video, now),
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
            Event::Liked { uri, liked } => {
                self.liked_cache.insert(uri.clone(), liked);
                if self.playback.track.as_ref().is_some_and(|t| t.uri == uri) {
                    self.liked = Some(liked);
                }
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
                // What's new, once after an update, when nothing else is open.
                if self.welcome_pending && self.overlay.is_none() {
                    self.welcome_pending = false;
                    self.overlay = Some(Overlay::Welcome);
                    self.effects.push(Effect::MarkWelcomed);
                }
            }
            ConnectionState::Reconnecting { .. } => {}
            ConnectionState::SignedOut { message } => {
                self.username = None;
                self.playlists = None;
                self.playlists_at = None;
                self.listings = Listings::default();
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
            // Pages and pop-ups that need a connection make no sense on the
            // sign-in screen.
            self.close_pages(now);
            if !matches!(
                self.overlay,
                Some(Overlay::ClientId { .. } | Overlay::Help | Overlay::Welcome)
            ) {
                self.close_overlay(now);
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
        if self.playback.track.is_some() && self.shows_theme() {
            // A theme fade already running carries on; otherwise fade the
            // new song's words in.
            if self.fade_in_level(now).is_none() {
                self.fade_in = Some((now, SONG_FADE));
            }
        }
        // The queue moves up by one when the new song was next in it.
        let new_uri = self.playback.track.as_ref().map(|t| t.uri.clone());
        self.queue = self.queue.take().map(|mut q| {
            // Only when a song is playing and it's the first in line: an
            // empty queue with nothing playing must not shift (that
            // removed from an empty list and crashed Ember).
            if new_uri.is_some() && q.first().map(|t| &t.uri) == new_uri.as_ref() {
                q.remove(0);
            }
            q
        });
        self.want_video();
        let Some(track) = self.playback.track.clone() else {
            self.liked = None;
            self.cover = None;
            self.lyrics = Lyrics::NotFound;
            self.set_colours(
                DEFAULT_ACCENT,
                theme::default_secondary(DEFAULT_ACCENT),
                now,
            );
            self.effects.push(Effect::SetTitle("Ember".into()));
            return;
        };
        if let Some(SleepTimer::EndOf(uri)) = &self.sleep
            && *uri != track.uri
        {
            self.sleep_now(now);
        }
        self.lyric_cursor = LyricCursor::default();
        self.liked = self.liked_cache.get(&track.uri).copied();
        if self.liked.is_none() && self.is_connected() && track.uri.starts_with("spotify:track:") {
            self.effects
                .push(Effect::Engine(Command::CheckLiked(track.uri.clone())));
        }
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
                self.set_colours(
                    DEFAULT_ACCENT,
                    theme::default_secondary(DEFAULT_ACCENT),
                    now,
                );
            }
        }

        // Always: "up next" is also what makes skipping instant.
        self.effects.push(Effect::Engine(Command::LoadQueue));
    }

    fn show_cover(&mut self, url: String, cover: Arc<Cover>, now: Instant) {
        self.set_colours(cover.accent.unwrap_or(DEFAULT_ACCENT), cover.secondary, now);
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
                        self.set_colours(
                            DEFAULT_ACCENT,
                            theme::default_secondary(DEFAULT_ACCENT),
                            now,
                        );
                    }
                    return;
                };
                self.cover_cache.put(url.clone(), cover.clone());
                self.page_art_asked.remove(&url);
                // An opened list's cover brings its colours.
                self.follow_colours(now);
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
                    self.trim_art();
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
            Loaded::Video { job, pictures } => self.on_video_loaded(job, pictures, now),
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

    /// Let go of the oldest theme art and page covers, each kind on its own:
    /// flicking through a library mustn't cost Vinyl its record.
    fn trim_art(&mut self) {
        for (pages, most) in [(false, ART_CACHE), (true, PAGE_ART_CACHE)] {
            let is_kind = |k: &ArtKey| (k.kind == ArtKind::Page) == pages;
            while self.art_order.iter().filter(|k| is_kind(k)).count() > most {
                let oldest = self.art_order.iter().position(is_kind);
                if let Some(old) = oldest.and_then(|at| self.art_order.remove(at)) {
                    self.art.remove(&old);
                }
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

    /// Theme art if it's ready, without asking for it.
    pub fn art_ready(&self, key: &ArtKey) -> Option<&[Picture]> {
        self.art.get(key).map(Vec::as_slice)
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

    /// How the letters of the song's title look right now: they shuffle into
    /// place when the song changes.
    pub fn title_settle(&self, now: Instant) -> Settle {
        Settle::new(self.change_progress(now) * 1.7, self.shuffle_tick(now))
    }

    /// Counts up while letters shuffle outside the lyrics.
    pub fn shuffle_tick(&self, now: Instant) -> u32 {
        (now.saturating_duration_since(self.started).as_millis() / 60) as u32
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
        let typing = matches!(
            self.overlay,
            Some(Overlay::Link { .. } | Overlay::ClientId { .. } | Overlay::Palette { .. })
        ) || (self.overlay.is_none() && self.page_types());
        let key = keymap::shortcut(key, typing);
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl && matches!(key.code, KeyCode::Char('c')) {
            self.quit();
            return;
        }
        if self.overlay.is_some() {
            self.on_overlay_key(key, now);
        } else if !self.pages.is_empty() {
            self.on_page_key(key, now);
        } else if self.in_player() {
            // Keys changed in config.toml become the player's own keys.
            if let Some(key) = bindings::current().translate(key) {
                self.on_player_key(key, now);
            }
        } else {
            self.on_sign_in_key(key);
        }
    }

    fn on_player_key(&mut self, key: KeyEvent, now: Instant) {
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if key.code == KeyCode::Char(':') || (ctrl && key.code == KeyCode::Char('k')) {
            self.open_palette();
            return;
        }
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
            // On the home screen: the lists there.
            KeyCode::Char(c @ '1'..='9')
                if self.playback.track.is_none()
                    && self.play_recent(usize::from(c as u8 - b'1')) => {}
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
            KeyCode::Tab | KeyCode::BackTab => self.toggle_panel(now),
            KeyCode::Char('/') => self.open_search(now),
            KeyCode::Char('l') => self.open_library(now),
            KeyCode::Char('h') => self.open_listening(now),
            KeyCode::Char('a') => self.open_this_album(now),
            KeyCode::Char('A') => self.open_this_artist(now),
            KeyCode::Char('v') => self.toggle_videos(now),
            KeyCode::Char('[') => self.jump_line(false, now),
            KeyCode::Char(']') => self.jump_line(true, now),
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
            KeyCode::Char('g') | KeyCode::Home => self.command(Command::PlayFromStart),
            KeyCode::Char('?') | KeyCode::F(1) => self.overlay = Some(Overlay::Help),
            KeyCode::Char('t') => {
                // Its preview is the player.
                self.close_pages(now);
                let selected = Look::ALL.iter().position(|l| *l == self.look).unwrap_or(0);
                self.overlay = Some(Overlay::Themes {
                    selected,
                    original: self.look,
                });
            }
            KeyCode::Char('f') => self.toggle_like(now),
            KeyCode::Char('z') => self.cycle_sleep(now),
            KeyCode::Char('X') => {
                // The next account has lists of its own.
                self.recents.clear();
                self.effects.push(Effect::SaveRecents(Vec::new()));
                self.command(Command::SignOut);
            }
            KeyCode::Char('E') => self.command(Command::SignInPlayer),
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
            self.close_overlay(now);
            return;
        }
        let typing = !matches!(overlay, Overlay::Themes { .. } | Overlay::Devices { .. });
        let moves = Move::of(key, typing);

        match overlay {
            Overlay::Themes { selected, .. } => {
                if let Some(moves) = moves {
                    *selected = moves.from(*selected, Look::ALL.len());
                    self.look = Look::ALL[*selected];
                    self.fade_in = Some((now, LOOK_FADE));
                } else if let KeyCode::Char(c @ '1'..='9') = key.code {
                    *selected = usize::from(c as u8 - b'1');
                    if self.look != Look::ALL[*selected] {
                        self.look = Look::ALL[*selected];
                        self.fade_in = Some((now, LOOK_FADE));
                    }
                } else if matches!(key.code, KeyCode::Enter | KeyCode::Char('t')) {
                    self.close_overlay(now);
                    self.effects.push(Effect::SaveLook(self.look));
                    self.want_video();
                    let name = self.look.name();
                    self.info(format!("{name} theme saved."), now);
                } else if key.code == KeyCode::Char('q') {
                    self.close_overlay(now);
                }
            }
            Overlay::Help | Overlay::Welcome => {
                if key.code == KeyCode::Char('l') && *overlay == Overlay::Welcome {
                    self.close_overlay(now);
                    self.open_library(now);
                } else if key.code == KeyCode::Char(':') {
                    self.close_overlay(now);
                    self.open_palette();
                } else if matches!(key.code, KeyCode::Char('?' | 'q') | KeyCode::Enter) {
                    self.close_overlay(now);
                }
            }
            Overlay::Palette { input, selected } => {
                let entries = actions::matching(&input.text);
                if let Some(moves) = moves {
                    *selected = moves.from(*selected, entries.len());
                } else if key.code == KeyCode::Enter {
                    if let Some(entry) = entries.get(*selected).cloned() {
                        self.close_overlay(now);
                        self.run_action(entry.action, now);
                    }
                } else if input.handle(key) {
                    *selected = 0;
                }
            }
            Overlay::Devices { selected } => {
                if let Some(moves) = moves {
                    *selected = moves.from(*selected, self.devices.len());
                } else if key.code == KeyCode::Enter {
                    if let Some(device) = self.devices.get(*selected).cloned() {
                        self.close_overlay(now);
                        if !device.is_active {
                            self.command(Command::TransferTo(device.id));
                        }
                    }
                } else if key.code == KeyCode::Char('q') {
                    self.close_overlay(now);
                }
            }
            Overlay::Link { input, error } => {
                if key.code == KeyCode::Enter {
                    match SpotifyLink::parse(input.trimmed()) {
                        Ok(link) => {
                            self.close_overlay(now);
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
                        self.close_overlay(now);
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
        let typing = self.page_types() && SpotifyLink::parse(text).is_err();
        match &mut self.overlay {
            Some(Overlay::Link { input, error }) => {
                input.paste(text);
                *error = None;
            }
            Some(Overlay::ClientId { input, error }) => {
                input.paste(text);
                *error = None;
            }
            Some(_) => {}
            // A link pasted anywhere plays; other text goes where it's typed.
            None if typing => self.edit(
                |input| {
                    input.paste(text);
                    true
                },
                now,
            ),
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
            MouseEventKind::Down(MouseButton::Left) if self.overlay.is_none() && in_player => {
                if let Some(bar) = self.hits.progress
                    && bar.contains(at)
                {
                    self.scrubbing = Some(0);
                    self.scrub_to(at.x, false, now);
                } else if let Some((rect, control)) = self
                    .hits
                    .controls
                    .iter()
                    .find(|(r, _)| r.contains(at))
                    .copied()
                {
                    self.click(control, rect, at, now);
                }
            }
            // Dragging along the bar moves the song with it, even past its ends.
            MouseEventKind::Drag(MouseButton::Left) if self.scrubbing.is_some() => {
                self.scrub_to(at.x, true, now);
            }
            MouseEventKind::Up(MouseButton::Left) => self.scrubbing = None,
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
                let up = mouse.kind == MouseEventKind::ScrollUp;
                let moves = if up { Move::Up } else { Move::Down };
                match &mut self.overlay {
                    Some(Overlay::Devices { selected }) => {
                        *selected = moves.from(*selected, self.devices.len())
                    }
                    Some(_) => {}
                    None if !self.pages.is_empty() => {
                        // Three rows at a time, without wrapping round.
                        if let Some(at) = self.page_selected() {
                            let last = self.page_rows().len().max(1) - 1;
                            let to = if up {
                                at.saturating_sub(SCROLL_ROWS)
                            } else {
                                (at + SCROLL_ROWS).min(last.max(at))
                            };
                            self.select_row(to, now);
                        }
                    }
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

    /// A press in the system's media controls or a media key.
    pub fn on_media_control(&mut self, control: crate::media_controls::Control, now: Instant) {
        use crate::media_controls::Control as C;
        if !self.is_connected() {
            return;
        }
        let playing = matches!(
            self.playback.status,
            PlayStatus::Playing | PlayStatus::Loading
        );
        match control {
            C::Toggle => self.play_pause(now),
            C::Play if !playing => self.play_pause(now),
            C::Pause | C::Stop if playing => {
                self.playback.toggle_optimistic(now);
                self.command(Command::Pause);
            }
            C::Play | C::Pause | C::Stop => {}
            C::Next => self.skip_next(now),
            C::Previous => self.skip_previous(now),
            C::SeekBy(ms) => self.seek_by(ms, now),
            C::SetPosition(ms) => {
                if self.playback.track.is_some() {
                    let ms = self.playback.seek(i64::from(ms), now);
                    self.command(Command::Seek(ms));
                }
            }
            C::SetVolume(level) => {
                self.muted_volume = None;
                self.set_volume((level.clamp(0.0, 1.0) * 100.0).round() as u8);
            }
            C::SetShuffle(on) => {
                self.playback.shuffle = on;
                self.command(Command::SetShuffle(on));
            }
            C::SetRepeat(mode) => {
                self.playback.repeat = mode;
                self.command(Command::SetRepeat(mode));
            }
            C::OpenUri(uri) => match SpotifyLink::parse(&uri) {
                Ok(link) => {
                    self.playback.status = PlayStatus::Loading;
                    self.command(Command::PlayLink(link));
                }
                Err(_) => self.error(format!("Not a Spotify link: {uri}"), now),
            },
        }
    }

    /// Something the person should fix (config.toml, Last.fm), shown as
    /// an error toast.
    pub fn problem(&mut self, text: String, now: Instant) {
        self.error(text, now);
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
        self.seek_fraction_with(fraction, false, now);
    }

    /// Seek to a fraction of the song. `snap` skips the bar's glide, for
    /// dragging, where the bar must stay under the pointer.
    fn seek_fraction_with(&mut self, fraction: f64, snap: bool, now: Instant) {
        let Some(duration) = self.playback.track.as_ref().map(|t| t.duration_ms) else {
            return;
        };
        let target = (f64::from(duration) * fraction.clamp(0.0, 1.0)) as i64;
        let ms = if snap {
            self.playback.seek_snap(target, now)
        } else {
            self.playback.seek(target, now)
        };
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

    /// Seek to the bar's column `x`. A press glides there; a drag (`snap`)
    /// follows the pointer exactly.
    fn scrub_to(&mut self, x: u16, snap: bool, now: Instant) {
        let Some(bar) = self.hits.progress.filter(|b| b.width > 1) else {
            return;
        };
        let x = x.clamp(bar.x, bar.right() - 1);
        let fraction = f64::from(x - bar.x) / f64::from(bar.width - 1);
        let Some(duration) = self.playback.track.as_ref().map(|t| t.duration_ms) else {
            return;
        };
        let target = (f64::from(duration) * fraction) as u32;
        // A drag reports every cell; only moves that change something count.
        if self.scrubbing == Some(target) {
            return;
        }
        self.scrubbing = Some(target);
        self.seek_fraction_with(fraction, snap, now);
    }

    fn click(&mut self, control: Control, rect: Rect, at: Position, now: Instant) {
        match control {
            Control::Like => self.toggle_like(now),
            Control::Shuffle => {
                let on = !self.playback.shuffle;
                self.playback.shuffle = on;
                self.command(Command::SetShuffle(on));
            }
            Control::Previous => self.skip_previous(now),
            Control::PlayPause => self.play_pause(now),
            Control::Next => self.skip_next(now),
            Control::Repeat => {
                let mode = self.playback.repeat.next();
                self.playback.repeat = mode;
                self.command(Command::SetRepeat(mode));
            }
            Control::Volume => {
                // Ten bars: the first click column is 10 %, the last 100 %.
                let bars = rect.width.max(1);
                let step = (at.x.saturating_sub(rect.x) + 1).min(bars);
                let percent = (u32::from(step) * 100 / u32::from(bars)) as u8;
                self.muted_volume = None;
                self.set_volume(percent);
            }
            // The chosen row opens or plays; another one is chosen first.
            Control::Row(row) => {
                if self.page_selected() == Some(row) {
                    self.use_row(now);
                } else {
                    self.select_row(row, now);
                }
            }
            Control::Lyric(line) => {
                if let Lyrics::Synced(lines) = &self.lyrics
                    && let Some((at, _)) = lines.get(line)
                {
                    let ms = self.playback.seek(i64::from(*at), now);
                    self.command(Command::Seek(ms));
                }
            }
            Control::Range(range) => self.show_range(range, now),
            Control::Recent(index) => {
                self.play_recent(index);
            }
            Control::Panel(panel) => {
                self.close_pages(now);
                if self.panel != panel {
                    self.toggle_panel(now);
                }
            }
            Control::Key(code) => self.on_player_key(KeyEvent::from(code), now),
        }
    }

    fn toggle_like(&mut self, now: Instant) {
        let Some(track) = self.playback.track.as_ref() else {
            return;
        };
        if !self.is_connected() {
            return;
        }
        if !track.uri.starts_with("spotify:track:") {
            self.info("Only songs can be liked.".into(), now);
            return;
        }
        let uri = track.uri.clone();
        let liked = !self.liked.unwrap_or(false);
        self.liked = Some(liked);
        self.liked_cache.insert(uri.clone(), liked);
        self.command(Command::SetLiked { uri, liked });
        self.info(
            if liked {
                "♥ Added to Liked Songs."
            } else {
                "Removed from Liked Songs."
            }
            .into(),
            now,
        );
    }

    /// Off, 15, 30, 45, 60, 90 minutes, the end of this song, off.
    fn cycle_sleep(&mut self, now: Instant) {
        let next = match &self.sleep {
            None => Some(SLEEP_STEPS[0]),
            Some(SleepTimer::At { minutes, .. }) => SLEEP_STEPS
                .iter()
                .copied()
                .find(|m| m > minutes)
                .or(Some(0)),
            Some(SleepTimer::EndOf(_)) => None,
        };
        self.sleep = match next {
            Some(0) => self
                .playback
                .track
                .as_ref()
                .map(|t| SleepTimer::EndOf(t.uri.clone())),
            Some(minutes) => Some(SleepTimer::At {
                until: now + Duration::from_secs(minutes * 60),
                minutes,
            }),
            None => None,
        };
        let text = match &self.sleep {
            None => "Sleep timer off.".to_owned(),
            Some(SleepTimer::At { minutes, .. }) => {
                format!("☾ Pausing in {minutes} minutes. Press z to change.")
            }
            Some(SleepTimer::EndOf(_)) => "☾ Pausing when this song ends.".to_owned(),
        };
        self.info(text, now);
    }

    fn sleep_now(&mut self, now: Instant) {
        self.sleep = None;
        if self.is_connected() && self.playback.is_playing() {
            self.playback.toggle_optimistic(now);
            self.command(Command::Pause);
            self.info("☾ Sleep timer: paused. Good night.".into(), now);
        }
    }

    /// Go to the lyric line after this one, or back to the start of this
    /// one (and from there to the one before).
    fn jump_line(&mut self, forward: bool, now: Instant) {
        let Lyrics::Synced(lines) = &self.lyrics else {
            self.info("This song has no timed lyrics to jump through.".into(), now);
            return;
        };
        let position = self.playback.position(now);
        let target = if forward {
            lines.iter().map(|(at, _)| *at).find(|at| *at > position)
        } else {
            let before = position.saturating_sub(LINE_AGAIN_MS);
            Some(
                lines
                    .iter()
                    .rev()
                    .map(|(at, _)| *at)
                    .find(|at| *at < before)
                    .unwrap_or(0),
            )
        };
        if let Some(at) = target {
            let ms = self.playback.seek(i64::from(at), now);
            self.command(Command::Seek(ms));
        }
    }

    fn toggle_panel(&mut self, now: Instant) {
        self.panel_since = Some(now);
        self.panel = match self.panel {
            Panel::Lyrics => {
                self.command(Command::LoadQueue);
                Panel::Queue
            }
            Panel::Queue => Panel::Lyrics,
        };
    }

    fn open_palette(&mut self) {
        self.overlay = Some(Overlay::Palette {
            input: Input::default(),
            selected: 0,
        });
    }

    /// Do what a palette entry says.
    fn run_action(&mut self, action: Action, now: Instant) {
        match action {
            Action::Key(code) => self.on_player_key(KeyEvent::from(code), now),
            Action::Theme(look) => {
                self.close_pages(now);
                if self.look != look {
                    self.look = look;
                    self.fade_in = Some((now, LOOK_FADE));
                }
                self.want_video();
                self.effects.push(Effect::SaveLook(look));
                self.info(format!("{} theme saved.", look.name()), now);
            }
        }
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
        // A toast replacing one on screen doesn't fade in again.
        let since = match &self.notice {
            Some(n) if n.opacity(now) > 0.5 => now - NOTICE_FADE_IN,
            _ => now,
        };
        self.notice = Some(Notice {
            text,
            kind,
            since,
            until: now + NOTICE_TIME + extra,
        });
    }
}

/// Moving the highlight in a list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Move {
    Up,
    Down,
    First,
    Last,
}

impl Move {
    /// What `key` does in a list. Where letters are being typed they aren't
    /// moves, only their ctrl combinations are.
    fn of(key: KeyEvent, typing: bool) -> Option<Move> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        Some(match key.code {
            KeyCode::Up => Move::Up,
            KeyCode::Down => Move::Down,
            KeyCode::Home => Move::First,
            KeyCode::End => Move::Last,
            KeyCode::Char('p' | 'k') if ctrl => Move::Up,
            KeyCode::Char('n' | 'j') if ctrl => Move::Down,
            KeyCode::Char('g') if ctrl || !typing => Move::First,
            KeyCode::Char('k') if !typing => Move::Up,
            KeyCode::Char('j') if !typing => Move::Down,
            _ => return None,
        })
    }

    /// The row to highlight next, of `len`. Up and down wrap around.
    fn from(self, selected: usize, len: usize) -> usize {
        let last = len.saturating_sub(1);
        match self {
            Move::Up => selected.checked_sub(1).unwrap_or(last).min(last),
            Move::Down if selected >= last => 0,
            Move::Down => selected + 1,
            Move::First => 0,
            Move::Last => last,
        }
    }
}

/// When to draw the next frame while something moves.
///
/// Frames land on a steady grid counted from start-up rather than "now
/// plus a frame": the time spent drawing doesn't stretch every frame, so
/// motion keeps an even beat. A turning record wakes exactly when its
/// picture changes, so no frame is shown twice or skipped.
fn next_frame(app: &App, now: Instant) -> Instant {
    if app.look == Look::Vinyl
        && app.shows_theme()
        && app.logo_animated
        && frame_interval(app, now) == vinyl_frame_time()
        && let Some(wait) = app.spin.until_step(
            now,
            f64::from(super::art::VINYL_TURN_MS) / super::art::VINYL_FRAMES as f64,
        )
    {
        return now + wait;
    }
    on_grid(app.started, now, frame_interval(app, now))
}

/// The first multiple of `interval` after `origin` that's later than `now`.
fn on_grid(origin: Instant, now: Instant, interval: Duration) -> Instant {
    let interval = interval.max(Duration::from_millis(1));
    let since = now.saturating_duration_since(origin).as_nanos();
    let step = interval.as_nanos();
    let next = (since / step + 1) * step;
    origin + Duration::from_nanos(u64::try_from(next).unwrap_or(u64::MAX))
}

/// One picture of the turning record.
fn vinyl_frame_time() -> Duration {
    Duration::from_millis(u64::from(
        super::art::VINYL_TURN_MS / super::art::VINYL_FRAMES as u32,
    ))
}

/// Redraw often enough for smooth motion, but no more.
fn frame_interval(app: &App, now: Instant) -> Duration {
    // Colour and cover fades get a smooth frame rate; the rest is calmer.
    let theme = app.shows_theme();
    let playing = app.playback.is_playing() && theme;
    if (theme && app.lyric_cursor.progress(now) < 1.0)
        || app.notice.as_ref().is_some_and(|n| n.fading(now))
        || app.overlay_motion.is_animating(now)
        || app.highlight.is_animating(now)
        || app.panel_fade_level(now).is_some()
        || (app.in_player() && app.playback.is_gliding(now))
    {
        // Small areas: 60 frames a second costs the terminal little.
        Duration::from_millis(16)
    } else if app.accent.is_animating(now)
        || app.cover.as_ref().is_some_and(|c| c.fading(now))
        || app.fade_in_level(now).is_some()
    {
        // Whole-screen colour changes: 30 a second keeps the output modest.
        Duration::from_millis(33)
    } else if app.look == Look::Wave && theme {
        // The bars, like cava: 60 frames a second, a small area to redraw.
        Duration::from_millis(16)
    } else if app.look == Look::Cassette && theme && app.spin.is_moving(now) {
        // The reels: smooth, and only the window changes.
        Duration::from_millis(33)
    } else if matches!(app.overlay, Some(Overlay::Welcome)) {
        // The light sweeping across the version.
        Duration::from_millis(33)
    } else if playing && app.look == Look::Horizon {
        // The grid rolls towards you: smooth, at 30 frames a second.
        Duration::from_millis(33)
    } else if playing && app.has_video() {
        // The song's video: a picture a tick.
        Duration::from_millis(u64::from(super::video::FRAME_MS))
    } else if app.look == Look::Valley && theme && app.spin.is_moving(now) {
        // The valley goes by slowly, a whole screen of characters at a
        // time: 12 frames a second look right and stay light.
        Duration::from_millis(83)
    } else if playing && app.look == Look::Aurora {
        // The sky drifts slowly; 15 frames a second is plenty.
        Duration::from_millis(66)
    } else if app.look == Look::Vinyl && theme && app.logo_animated && app.spin.is_moving(now) {
        // One frame of the record per tick, 24 a second.
        vinyl_frame_time()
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

    #[test]
    fn one_key_goes_to_the_first_song() {
        for code in [KeyCode::Char('g'), KeyCode::Char('ل'), KeyCode::Home] {
            let mut app = connected();
            press(&mut app, code);
            let effects = app.take_effects();
            assert!(
                matches!(effects[..], [Effect::Engine(Command::PlayFromStart)]),
                "{code:?}: {effects:?}"
            );
        }
    }

    #[test]
    fn windows_jump_to_the_first_row() {
        let mut app = connected();
        press(&mut app, KeyCode::Char('t'));
        press(&mut app, KeyCode::End);
        assert_eq!(app.look, Look::ALL[Look::ALL.len() - 1]);
        press(&mut app, KeyCode::Char('g'));
        assert_eq!(app.look, Look::ALL[0]);
        press(&mut app, KeyCode::Esc);

        // In the search window g is a letter; home and ctrl+g move.
        press(&mut app, KeyCode::Char('/'));
        press(&mut app, KeyCode::Char('g'));
        let Some(Page::Search(search)) = app.pages.last_mut() else {
            panic!("search is open");
        };
        assert_eq!(search.input.text, "g");
        search.results = vec![
            CatalogItem {
                kind: CatalogKind::Track,
                uri: "spotify:track:a".into(),
                name: "Song".into(),
                detail: "Artist".into(),
                ..CatalogItem::default()
            };
            3
        ];
        search.selected = 2;
        press(&mut app, KeyCode::Home);
        let Some(Page::Search(search)) = app.page() else {
            panic!("search is still open");
        };
        assert_eq!((search.selected, search.input.text.as_str()), (0, "g"));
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
    fn lyric_keys_jump_from_line_to_line() {
        let mut app = connected();
        let track = Event::Playback(PlaybackUpdate::Track(track("spotify:track:a")));
        app.on_engine(track, Instant::now());
        let lines = [10_000, 20_000, 30_000].map(|at| (at, "la".to_owned()));
        app.lyrics = Lyrics::Synced(lines.to_vec());
        let jump = |app: &mut App, key| {
            app.take_effects();
            press(app, KeyCode::Char(key));
            match app.take_effects()[..] {
                [Effect::Engine(Command::Seek(ms))] => Some(ms),
                _ => None,
            }
        };
        assert_eq!(jump(&mut app, ']'), Some(10_000));
        assert_eq!(jump(&mut app, ']'), Some(20_000));
        assert_eq!(jump(&mut app, ']'), Some(30_000));
        assert_eq!(jump(&mut app, ']'), None, "no line after the last");
        assert_eq!(jump(&mut app, '['), Some(20_000));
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
    fn stopping_with_an_empty_queue_does_not_crash() {
        let mut app = connected();
        playing(&mut app, "spotify:track:a");
        app.on_engine(Event::Queue(Vec::new()), Instant::now());
        app.playback.track = None;
        app.on_track_changed(Instant::now());
        assert_eq!(app.queue.as_ref().map(Vec::len), Some(0));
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
        app.look = Look::Flow;
        playing(&mut app, "spotify:track:a");
        app.take_effects();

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
    fn command_palette_runs_what_it_finds() {
        let mut app = connected();
        playing(&mut app, "spotify:track:a");
        app.take_effects();

        // ctrl+k opens the palette and doesn't pause.
        app.on_terminal(
            TermEvent::Key(KeyEvent::new(KeyCode::Char('k'), KeyModifiers::CONTROL)),
            Instant::now(),
        );
        assert!(matches!(app.overlay, Some(Overlay::Palette { .. })));
        assert!(app.take_effects().is_empty());
        for c in "horizon".chars() {
            press(&mut app, KeyCode::Char(c));
        }
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.look, Look::Horizon);
        assert!(app.overlay.is_none());
        assert!(
            app.take_effects()
                .contains(&Effect::SaveLook(Look::Horizon))
        );

        // ":" opens it too, and an entry acts like its key.
        press(&mut app, KeyCode::Char(':'));
        for c in "next".chars() {
            press(&mut app, KeyCode::Char(c));
        }
        press(&mut app, KeyCode::Enter);
        assert!(app.take_effects().contains(&Effect::Engine(Command::Next)));

        // Entries that open a pop-up leave it open.
        press(&mut app, KeyCode::Char(':'));
        for c in "search".chars() {
            press(&mut app, KeyCode::Char(c));
        }
        press(&mut app, KeyCode::Enter);
        assert!(matches!(app.page(), Some(Page::Search(_))));
    }

    #[test]
    fn whats_new_shows_once_after_connecting() {
        let mut app = App::new(false, true, true);
        app.welcome_pending = true;
        app.on_engine(
            Event::Connection(ConnectionState::Connected {
                username: "me".into(),
            }),
            Instant::now(),
        );
        assert_eq!(app.overlay, Some(Overlay::Welcome));
        assert!(app.take_effects().contains(&Effect::MarkWelcomed));
        press(&mut app, KeyCode::Enter);
        assert!(app.overlay.is_none());
        // Reconnecting doesn't show it again.
        app.on_engine(
            Event::Connection(ConnectionState::Connected {
                username: "me".into(),
            }),
            Instant::now(),
        );
        assert!(app.overlay.is_none());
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
    fn arabic_layout_keys_control_the_player() {
        let mut app = connected();
        app.on_engine(
            Event::Playback(PlaybackUpdate::Track(track("spotify:track:a"))),
            Instant::now(),
        );
        app.on_engine(Event::Playback(PlaybackUpdate::Playing), Instant::now());
        app.take_effects();

        // ى is n, س is s, ٥ is 5.
        press(&mut app, KeyCode::Char('ى'));
        press(&mut app, KeyCode::Char('س'));
        press(&mut app, KeyCode::Char('٥'));
        assert_eq!(
            app.take_effects(),
            vec![
                Effect::Engine(Command::Next),
                Effect::Engine(Command::SetShuffle(true)),
                Effect::Engine(Command::Seek(100_000)),
            ]
        );

        // ظ is /, which opens search; Arabic typed there stays Arabic.
        press(&mut app, KeyCode::Char('ظ'));
        press(&mut app, KeyCode::Char('م'));
        let Some(Page::Search(search)) = app.page() else {
            panic!("search should be open");
        };
        assert_eq!(search.input.text, "م");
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
            ..CatalogItem::default()
        };
        app.on_engine(
            Event::SearchResults {
                query: "old".into(),
                items: vec![item.clone()],
            },
            Instant::now(),
        );
        let Some(Page::Search(search)) = app.page() else {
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
    fn like_toggles_at_once_and_checks_new_songs() {
        let mut app = connected();
        playing(&mut app, "spotify:track:a");
        let effects = app.take_effects();
        assert!(effects.contains(&Effect::Engine(Command::CheckLiked(
            "spotify:track:a".into()
        ))));
        app.on_engine(
            Event::Liked {
                uri: "spotify:track:a".into(),
                liked: false,
            },
            Instant::now(),
        );
        assert_eq!(app.liked, Some(false));
        press(&mut app, KeyCode::Char('f'));
        assert_eq!(app.liked, Some(true), "shown before Spotify answers");
        assert!(
            app.take_effects()
                .contains(&Effect::Engine(Command::SetLiked {
                    uri: "spotify:track:a".into(),
                    liked: true,
                }))
        );
        // Coming back to a song uses what's known, without asking again.
        playing(&mut app, "spotify:track:b");
        playing(&mut app, "spotify:track:a");
        assert_eq!(app.liked, Some(true));
        assert!(
            !app.take_effects()
                .contains(&Effect::Engine(Command::CheckLiked(
                    "spotify:track:a".into()
                )))
        );
    }

    #[test]
    fn sleep_timer_cycles_and_pauses() {
        let mut app = connected();
        playing(&mut app, "spotify:track:a");
        app.take_effects();
        let now = Instant::now();
        press(&mut app, KeyCode::Char('z'));
        assert!(matches!(
            app.sleep,
            Some(SleepTimer::At { minutes: 15, .. })
        ));
        for _ in 0..4 {
            press(&mut app, KeyCode::Char('z'));
        }
        assert!(matches!(
            app.sleep,
            Some(SleepTimer::At { minutes: 90, .. })
        ));
        press(&mut app, KeyCode::Char('z'));
        assert_eq!(app.sleep, Some(SleepTimer::EndOf("spotify:track:a".into())));
        press(&mut app, KeyCode::Char('z'));
        assert_eq!(app.sleep, None);

        press(&mut app, KeyCode::Char('z'));
        app.take_effects();
        app.on_tick(now + Duration::from_secs(16 * 60));
        assert_eq!(app.take_effects(), vec![Effect::Engine(Command::Pause)]);
        assert_eq!(app.sleep, None);
        assert_eq!(app.playback.status, PlayStatus::Paused);

        // End of song: pauses when the next one starts.
        playing(&mut app, "spotify:track:a");
        app.sleep = Some(SleepTimer::EndOf("spotify:track:a".into()));
        app.take_effects();
        playing(&mut app, "spotify:track:b");
        assert!(app.take_effects().contains(&Effect::Engine(Command::Pause)));
    }

    #[test]
    fn a_playing_screen_wakes_when_something_changes() {
        let mut app = connected();
        app.look = Look::Flow;
        let now = Instant::now();
        // Reported a moment ago, so the bar's glide to it has finished.
        let then = now - Duration::from_millis(300);
        app.on_engine(
            Event::Playback(PlaybackUpdate::Track(track("spotify:track:a"))),
            then,
        );
        app.on_engine(Event::Playback(PlaybackUpdate::Playing), then);
        app.on_engine(Event::Playback(PlaybackUpdate::Position(10_100)), then);
        app.fade_in = None;
        app.notice = None;
        app.lyrics = Lyrics::Synced(vec![(10_700, "line".into()), (20_000, "next".into())]);
        // 200 s over a 101-cell bar: a half cell every second.
        app.hits.progress = Some(Rect::new(0, 0, 101, 1));
        let wake = app.next_wake(now).unwrap();
        // Lyric line at 10.7 s, shown 250 ms early: 50 ms from 10.4 s.
        let wait = wake.duration_since(now).as_millis();
        assert!((45..=60).contains(&wait), "woke after {wait} ms");

        app.on_engine(Event::Playback(PlaybackUpdate::Paused), now);
        assert_eq!(app.next_wake(now), None, "paused: sleeps");
    }

    #[test]
    fn dragging_the_bar_seeks_only_when_the_spot_changes() {
        let mut app = connected();
        playing(&mut app, "spotify:track:a");
        app.take_effects();
        app.hits.progress = Some(Rect::new(10, 5, 101, 1));
        let mouse = |kind, column| {
            TermEvent::Mouse(MouseEvent {
                kind,
                column,
                row: 5,
                modifiers: KeyModifiers::NONE,
            })
        };
        let now = Instant::now();
        app.on_terminal(mouse(MouseEventKind::Down(MouseButton::Left), 60), now);
        app.on_terminal(mouse(MouseEventKind::Drag(MouseButton::Left), 60), now);
        app.on_terminal(mouse(MouseEventKind::Drag(MouseButton::Left), 200), now);
        app.on_terminal(mouse(MouseEventKind::Drag(MouseButton::Left), 210), now);
        app.on_terminal(mouse(MouseEventKind::Up(MouseButton::Left), 210), now);
        app.on_terminal(mouse(MouseEventKind::Drag(MouseButton::Left), 30), now);
        let seeks: Vec<_> = app
            .take_effects()
            .into_iter()
            .filter(|e| matches!(e, Effect::Engine(Command::Seek(_))))
            .collect();
        // Halfway, then the end (clamped, once); nothing after letting go.
        assert_eq!(
            seeks,
            vec![
                Effect::Engine(Command::Seek(100_000)),
                Effect::Engine(Command::Seek(199_500)),
            ]
        );
    }

    #[test]
    fn clicking_buttons() {
        let mut app = connected();
        playing(&mut app, "spotify:track:a");
        app.take_effects();
        app.hits.controls = vec![
            (Rect::new(0, 0, 4, 1), Control::PlayPause),
            (Rect::new(10, 0, 10, 1), Control::Volume),
            (Rect::new(30, 0, 6, 1), Control::Panel(Panel::Queue)),
            (Rect::new(40, 0, 6, 1), Control::Key(KeyCode::Char('/'))),
        ];
        let click = |column| {
            TermEvent::Mouse(MouseEvent {
                kind: MouseEventKind::Down(MouseButton::Left),
                column,
                row: 0,
                modifiers: KeyModifiers::NONE,
            })
        };
        app.on_terminal(click(2), Instant::now());
        assert_eq!(app.playback.status, PlayStatus::Paused);
        app.on_terminal(click(16), Instant::now());
        assert_eq!(app.playback.volume, 70);
        // The navigation: clicking where you already are changes nothing.
        app.on_terminal(click(32), Instant::now());
        app.on_terminal(click(32), Instant::now());
        assert_eq!(app.panel, Panel::Queue);
        app.on_terminal(click(42), Instant::now());
        assert!(matches!(app.page(), Some(Page::Search(_))));
    }

    #[test]
    fn lyric_cursor_glides_between_neighbours_and_snaps_on_jumps() {
        let now = Instant::now();
        let mut cursor = LyricCursor::default();
        cursor.follow(Some(3), now);
        assert_eq!(cursor.progress(now), 1.0, "first line: no glide");
        cursor.follow(Some(4), now);
        assert_eq!(cursor.previous, Some(3));
        assert!(cursor.progress(now) < 0.1);
        assert_eq!(cursor.progress(now + LYRIC_GLIDE), 1.0);
        cursor.follow(Some(40), now);
        assert_eq!(cursor.previous, None, "seeking far snaps");
    }

    #[test]
    fn pop_ups_fade_in_and_out_and_the_highlight_glides() {
        let mut app = connected();
        let now = Instant::now();
        press(&mut app, KeyCode::Char('d'));
        app.sync_motion(now);
        assert_eq!(app.overlay_motion.open_level(now), 0.0);
        assert!(app.next_wake(now).is_some(), "animates while opening");
        assert_eq!(app.overlay_motion.open_level(now + OVERLAY_OPEN), 1.0);
        // The first row is highlighted at once; moving glides.
        assert_eq!(app.highlight.weight(0, now), 1.0);
        app.highlight.follow(Some(1), now);
        assert_eq!(app.highlight.weight(1, now), 0.0);
        assert_eq!(app.highlight.weight(0, now), 1.0);
        assert_eq!(app.highlight.weight(1, now + HIGHLIGHT_GLIDE), 1.0);
        assert_eq!(app.highlight.weight(0, now + HIGHLIGHT_GLIDE), 0.0);

        app.on_terminal(
            TermEvent::Key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)),
            now,
        );
        assert!(app.overlay.is_none());
        assert!(app.overlay_motion.closing.is_some());
        assert!(app.overlay_motion.close_level(now) > 0.9);
        let later = now + OVERLAY_CLOSE;
        app.sync_motion(later);
        assert!(app.overlay_motion.closing.is_none());
    }

    #[test]
    fn list_steps_wrap() {
        assert_eq!(Move::Up.from(0, 3), 2);
        assert_eq!(Move::Down.from(2, 3), 0);
        assert_eq!(Move::Down.from(0, 0), 0);
        assert_eq!(Move::First.from(2, 3), 0);
        assert_eq!(Move::Last.from(0, 3), 2);
        assert_eq!(Move::Last.from(0, 0), 0);
    }
}
