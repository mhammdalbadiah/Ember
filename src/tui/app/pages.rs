//! Full-screen pages: the library, search, an opened list, and "Your
//! listening". They stack, so going back from an album found on an artist's
//! page returns to the artist. The player keeps running underneath, with its
//! song along the bottom.

use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::{App, Effect, LOOK_FADE, Move, SEARCH_DEBOUNCE, Search};
use crate::{
    engine::{CatalogItem, CatalogKind, Command, Listing, web::api::MAX_TRACKS},
    history::{Listen, Range, Stats},
    tui::{input::Input, playback::PlayStatus},
};

/// A page fades in over this long.
pub const PAGE_FADE: Duration = Duration::from_millis(260);
/// How long the selection rests before its picture is fetched, so flying
/// through a list doesn't download everything on the way.
pub const ART_RESTS: Duration = Duration::from_millis(140);
/// Playlists older than this are asked for again when the library opens.
const PLAYLISTS_AGE: Duration = Duration::from_secs(5 * 60);
/// The same for an opened list. (Spotify's versions tell when a saved
/// playlist is out of date; this covers the others.)
const LISTING_AGE: Duration = Duration::from_secs(10 * 60);
/// The next songs load when the selection is this close to the end.
const NEAR_END: usize = 20;
/// Filtering looks through the whole list, loading it as needed, up to this
/// many songs.
const FILTER_LOADS: usize = 1_000;
/// Rows that page up and page down move by.
const LEAP: usize = 10;
/// Lists on the home screen.
pub const RECENTS: usize = 5;

#[derive(Debug, Clone, PartialEq)]
pub enum Page {
    Library(Library),
    Search(Search),
    List(List),
    Listening(Listening),
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Library {
    pub filter: Input,
    pub selected: usize,
}

/// An opened playlist, album, artist or Liked Songs.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct List {
    pub item: CatalogItem,
    pub filter: Input,
    pub selected: usize,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Listening {
    pub range: Range,
    pub selected: usize,
    pub stats: Stats,
}

/// What has been loaded of the lists opened so far.
#[derive(Debug, Default)]
pub struct Listings {
    known: HashMap<String, (Instant, Listing)>,
    /// Where each list is being loaded from.
    loading: HashMap<String, u32>,
    failed: HashMap<String, String>,
}

impl Listings {
    pub fn get(&self, uri: &str) -> Option<&Listing> {
        self.known.get(uri).map(|(_, l)| l)
    }

    pub fn is_loading(&self, uri: &str) -> bool {
        self.loading.contains_key(uri)
    }

    /// Why the last try didn't work.
    pub fn problem(&self, uri: &str) -> Option<&str> {
        self.failed.get(uri).map(String::as_str)
    }
}

/// A list's rows that match the filter, each with its place in the list.
pub fn matching<'a>(
    items: &'a [CatalogItem],
    filter: &Input,
) -> impl Iterator<Item = (usize, &'a CatalogItem)> {
    let needle = filter.trimmed().to_lowercase();
    items.iter().enumerate().filter(move |(_, i)| {
        needle.is_empty()
            || i.name.to_lowercase().contains(&needle)
            || i.detail.to_lowercase().contains(&needle)
            || i.album
                .as_ref()
                .is_some_and(|a| a.to_lowercase().contains(&needle))
    })
}

impl App {
    /// The page on screen, if one is open.
    pub fn page(&self) -> Option<&Page> {
        self.pages.last()
    }

    /// Whether the open page takes letters as text.
    pub(super) fn page_types(&self) -> bool {
        matches!(
            self.page(),
            Some(Page::Library(_) | Page::Search(_) | Page::List(_))
        )
    }

    /// The rows of the open page: each item, and its place in the full list.
    pub fn page_rows(&self) -> Vec<(usize, &CatalogItem)> {
        match self.page() {
            Some(Page::Library(l)) => {
                matching(self.playlists.as_deref().unwrap_or_default(), &l.filter).collect()
            }
            // Before anything is typed: the lists played lately.
            Some(Page::Search(s)) if s.input.trimmed().is_empty() => {
                self.recents.iter().enumerate().collect()
            }
            Some(Page::Search(s)) => s.results.iter().enumerate().collect(),
            Some(Page::List(l)) => self
                .listings
                .get(&l.item.uri)
                .map(|listing| matching(&listing.items, &l.filter).collect())
                .unwrap_or_default(),
            Some(Page::Listening(_)) | None => Vec::new(),
        }
    }

    fn page_len(&self) -> usize {
        match self.page() {
            Some(Page::Listening(l)) => l.stats.songs.len(),
            _ => self.page_rows().len(),
        }
    }

    pub fn page_selected(&self) -> Option<usize> {
        let selected = match self.page()? {
            Page::Library(l) => l.selected,
            Page::Search(s) => s.selected,
            Page::List(l) => l.selected,
            Page::Listening(l) => l.selected,
        };
        let len = self.page_len();
        (len > 0).then(|| selected.min(len - 1))
    }

    pub(super) fn select_row(&mut self, row: usize, now: Instant) {
        let selected = match self.pages.last_mut() {
            Some(Page::Library(l)) => &mut l.selected,
            Some(Page::Search(s)) => &mut s.selected,
            Some(Page::List(l)) => &mut l.selected,
            Some(Page::Listening(l)) => &mut l.selected,
            None => return,
        };
        if *selected != row {
            *selected = row;
            self.page_moved = Some(now);
        }
        self.load_more();
    }

    fn chosen(&self) -> Option<CatalogItem> {
        let rows = self.page_rows();
        rows.get(self.page_selected()?).map(|(_, i)| (*i).clone())
    }

    // ---- opening and closing ---------------------------------------------

    fn page_changed(&mut self, now: Instant) {
        self.page_since = Some(now);
        self.page_moved = Some(now);
        self.fade_in = Some((now, PAGE_FADE));
        // No blend from the last song's backdrop when Glass comes back.
        self.backdrop_from = None;
        self.follow_colours(now);
    }

    fn push_page(&mut self, page: Page, now: Instant) {
        self.pages.push(page);
        self.page_changed(now);
    }

    pub(super) fn close_page(&mut self, now: Instant) {
        if self.pages.pop().is_some() {
            self.page_changed(now);
            if self.pages.is_empty() {
                self.fade_in = Some((now, LOOK_FADE));
            }
            // The list may have changed while it was covered.
            self.refresh_listening();
        }
    }

    /// Back to the player.
    pub(super) fn close_pages(&mut self, now: Instant) {
        if !self.pages.is_empty() {
            self.pages.clear();
            self.page_changed(now);
        }
    }

    pub(super) fn open_library(&mut self, now: Instant) {
        self.pages.clear();
        self.push_page(Page::Library(Library::default()), now);
        let fresh = self
            .playlists_at
            .is_some_and(|at| now.saturating_duration_since(at) < PLAYLISTS_AGE);
        if !fresh || self.playlists.is_none() {
            self.load_playlists();
        }
    }

    fn load_playlists(&mut self) {
        self.playlists_error = None;
        self.command(Command::LoadPlaylists);
    }

    pub(super) fn open_search(&mut self, now: Instant) {
        self.pages.clear();
        self.push_page(Page::Search(Search::default()), now);
    }

    /// Open a playlist, album, artist or Liked Songs.
    pub(super) fn open_list(&mut self, item: CatalogItem, now: Instant) {
        // Opening what's already open changes nothing.
        if matches!(self.page(), Some(Page::List(l)) if l.item.uri == item.uri) {
            return;
        }
        let old = self
            .listings
            .known
            .get(&item.uri)
            .is_none_or(|(at, _)| now.saturating_duration_since(*at) > LISTING_AGE);
        if old {
            self.load_listing(&item, 0);
        }
        let list = List {
            item,
            ..List::default()
        };
        self.push_page(Page::List(list), now);
    }

    pub(super) fn open_this_album(&mut self, now: Instant) {
        let album = self.playback.track.as_ref().and_then(|t| {
            Some(CatalogItem {
                kind: CatalogKind::Album,
                uri: t.album_uri.clone()?,
                name: t.album.clone()?,
                detail: t.artist_line(),
                art_url: t.art_url.clone(),
                ..CatalogItem::default()
            })
        });
        match album {
            Some(album) => self.open_list(album, now),
            None => self.info("There's no album to open here.".into(), now),
        }
    }

    pub(super) fn open_this_artist(&mut self, now: Instant) {
        let artist = self.playback.track.as_ref().and_then(|t| {
            Some(CatalogItem {
                kind: CatalogKind::Artist,
                uri: t.artist_uri.clone()?,
                name: t.artists.first()?.clone(),
                ..CatalogItem::default()
            })
        });
        match artist {
            Some(artist) => self.open_list(artist, now),
            None => self.info("There's no artist to open here.".into(), now),
        }
    }

    pub(super) fn open_listening(&mut self, now: Instant) {
        self.pages.clear();
        self.push_page(Page::Listening(Listening::default()), now);
        self.refresh_listening();
        // Ember only just started counting: begin with what Spotify
        // remembers of the last songs.
        if self.listens.is_empty() && self.history_on && self.is_connected() {
            self.command(Command::LoadRecent);
        }
    }

    // ---- listening history -------------------------------------------------

    /// Add up the numbers of the "Your listening" page again.
    fn refresh_listening(&mut self) {
        if let Some(Page::Listening(l)) = self.pages.last_mut() {
            l.stats = crate::history::stats(&self.listens, l.range, &chrono::Local::now());
        }
    }

    /// A song was listened to.
    pub fn add_listens(&mut self, listens: Vec<Listen>) {
        if listens.is_empty() {
            return;
        }
        self.effects.push(Effect::SaveListens(listens.clone()));
        self.listens.extend(listens);
        self.refresh_listening();
        self.refresh_summary();
    }

    /// The history from disk.
    pub fn set_listens(&mut self, listens: Vec<Listen>) {
        self.listens = listens;
        self.refresh_summary();
    }

    /// Songs Spotify remembers, for a history that's still empty.
    pub(super) fn on_recent(&mut self, listens: Vec<Listen>) {
        if self.listens.is_empty() {
            self.add_listens(listens);
        }
    }

    fn refresh_summary(&mut self) {
        let s = crate::history::stats(&self.listens, Range::Week, &chrono::Local::now());
        self.summary = (s.today_ms, s.streak);
    }

    // ---- loading -----------------------------------------------------------

    fn load_listing(&mut self, item: &CatalogItem, offset: u32) {
        if self.listings.loading.contains_key(&item.uri) {
            return;
        }
        self.listings.loading.insert(item.uri.clone(), offset);
        self.listings.failed.remove(&item.uri);
        self.command(Command::OpenList {
            item: item.clone(),
            offset,
        });
    }

    pub(super) fn on_listing(&mut self, offset: u32, listing: Listing, now: Instant) {
        self.listings.loading.remove(&listing.uri);
        self.listings.failed.remove(&listing.uri);
        if offset == 0 {
            self.listings
                .known
                .insert(listing.uri.clone(), (now, listing));
            // A new picture may have come along.
            self.page_moved = Some(now);
        } else if let Some((_, known)) = self.listings.known.get_mut(&listing.uri) {
            known.extend(offset, listing);
        }
        self.load_more();
    }

    pub(super) fn on_listing_failed(&mut self, uri: String, message: String, now: Instant) {
        self.listings.loading.remove(&uri);
        // What's there stays; a toast says the rest didn't come.
        if self.listings.known.contains_key(&uri) {
            self.error(message.clone(), now);
        }
        self.listings.failed.insert(uri, message);
    }

    /// Load the next songs when the selection nears the end of what's here,
    /// or while a filter is looking for something.
    fn load_more(&mut self) {
        let Some(Page::List(list)) = self.page() else {
            return;
        };
        let item = list.item.clone();
        let filtering = !list.filter.trimmed().is_empty();
        let selected = self.page_selected().unwrap_or(0);
        let Some(listing) = self.listings.get(&item.uri) else {
            return;
        };
        let Some(next) = listing.next else { return };
        let near = selected + NEAR_END >= self.page_rows().len();
        let wanted = if filtering {
            listing.items.len() < FILTER_LOADS
        } else {
            near
        };
        // After a failure it's up to the person to try again.
        if wanted && self.listings.problem(&item.uri).is_none() {
            self.load_listing(&item, next);
        }
    }

    /// Load the open page again.
    fn refresh_page(&mut self) {
        match self.pages.last() {
            Some(Page::Library(_)) => self.load_playlists(),
            Some(Page::List(l)) => {
                let item = l.item.clone();
                self.load_listing(&item, 0);
            }
            _ => {}
        }
    }

    // ---- pictures and colours ----------------------------------------------

    /// The picture the open page wants: the list's own, or the chosen item's.
    pub fn page_art(&self) -> Option<String> {
        match self.page()? {
            Page::List(l) => {
                let listing = self.listings.get(&l.item.uri);
                l.item
                    .art_url
                    .clone()
                    .or_else(|| listing.and_then(|l| l.art_url.clone()))
                    // Liked Songs has none: the newest song's stands in.
                    .or_else(|| listing.and_then(|l| l.items.first()?.art_url.clone()))
            }
            Page::Listening(l) => l.stats.songs.get(self.page_selected()?)?.art.clone(),
            _ => {
                let rows = self.page_rows();
                rows.get(self.page_selected()?)?.1.art_url.clone()
            }
        }
    }

    /// When the open page's picture should be fetched.
    pub(super) fn page_art_due(&self) -> Option<Instant> {
        let url = self.page_art()?;
        let missing = self.cover_cache.get(&url).is_none() && !self.page_art_asked.contains(&url);
        // A list's own picture gives the page its colours: no waiting.
        let rests = match self.page() {
            Some(Page::List(_)) => Duration::ZERO,
            _ => ART_RESTS,
        };
        missing.then(|| self.page_moved.unwrap_or(self.started) + rests)
    }

    pub(super) fn fetch_page_art(&mut self, now: Instant) {
        if self.page_art_due().is_some_and(|due| due <= now)
            && let Some(url) = self.page_art()
        {
            self.page_art_asked.insert(url.clone());
            if self.cover_loading.as_ref() != Some(&url) {
                self.effects.push(Effect::FetchCover(url));
            }
        }
    }

    // ---- playing -----------------------------------------------------------

    /// Remember a list for the home screen.
    fn remember_list(&mut self, item: &CatalogItem) {
        if !item.is_list() {
            return;
        }
        let mut item = item.clone();
        item.art_url = item.art_url.or_else(|| self.page_art());
        self.recents.retain(|r| r.uri != item.uri);
        self.recents.insert(0, item);
        self.recents.truncate(RECENTS);
        self.effects.push(Effect::SaveRecents(self.recents.clone()));
    }

    /// Play an item by itself: a song, or a list from its start.
    pub(super) fn play_item(&mut self, item: &CatalogItem) {
        self.remember_list(item);
        self.playback.status = PlayStatus::Loading;
        self.command(Command::PlayUri(item.uri.clone()));
    }

    /// Play the open list from the song at `place` in it.
    fn play_from(&mut self, place: usize) {
        let Some(Page::List(list)) = self.page() else {
            return;
        };
        let list = list.item.clone();
        let Some(listing) = self.listings.get(&list.uri) else {
            return;
        };
        let rest: Vec<String> = listing
            .items
            .iter()
            .skip(place)
            .filter(|i| i.kind == CatalogKind::Track)
            .map(|i| i.uri.clone())
            .take(MAX_TRACKS)
            .collect();
        let Some(track) = rest.first().cloned() else {
            return;
        };
        self.remember_list(&list);
        self.playback.status = PlayStatus::Loading;
        self.command(Command::PlayFrom {
            list: list.uri,
            track,
            rest,
        });
    }

    fn shuffle_list(&mut self, item: &CatalogItem) {
        self.playback.shuffle = true;
        self.command(Command::SetShuffle(true));
        self.play_item(item);
    }

    /// The list the open page is about: itself, or the chosen one.
    fn list_at_hand(&self) -> Option<CatalogItem> {
        match self.page()? {
            Page::List(l) => Some(l.item.clone()),
            _ => self.chosen().filter(CatalogItem::is_list),
        }
    }

    /// Enter, or a click on the chosen row.
    pub(super) fn use_row(&mut self, now: Instant) {
        if let Some(Page::Listening(l)) = self.page() {
            let song = self
                .page_selected()
                .and_then(|i| l.stats.songs.get(i)?.uri.clone());
            if let Some(uri) = song {
                self.playback.status = PlayStatus::Loading;
                self.command(Command::PlayUri(uri));
            }
            return;
        }
        let in_list = matches!(self.page(), Some(Page::List(_)));
        let place = {
            let rows = self.page_rows();
            self.page_selected()
                .and_then(|i| rows.get(i).map(|(place, _)| *place))
        };
        let (Some(place), Some(item)) = (place, self.chosen()) else {
            return;
        };
        if item.is_list() {
            self.open_list(item, now);
        } else if in_list {
            self.play_from(place);
        } else {
            // A song from search: on to the player, as it starts.
            self.play_item(&item);
            self.close_pages(now);
        }
    }

    /// Play one of the lists on the home screen.
    pub(super) fn play_recent(&mut self, index: usize) -> bool {
        let item = self.recents.get(index).cloned();
        if let Some(item) = &item {
            self.play_item(item);
        }
        item.is_some()
    }

    // ---- keys --------------------------------------------------------------

    pub(super) fn on_page_key(&mut self, key: KeyEvent, now: Instant) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl && key.code == KeyCode::Char('k') {
            self.open_palette();
            return;
        }
        let typed = match self.page() {
            Some(Page::Library(l)) => !l.filter.text.is_empty(),
            Some(Page::Search(s)) => !s.input.text.is_empty(),
            Some(Page::List(l)) => !l.filter.text.is_empty(),
            Some(Page::Listening(_)) => {
                self.on_listening_key(key, now);
                return;
            }
            None => return,
        };
        let len = self.page_len();
        let selected = self.page_selected().unwrap_or(0);
        let moved = match key.code {
            KeyCode::PageUp => Some(selected.saturating_sub(LEAP)),
            KeyCode::PageDown => Some((selected + LEAP).min(len.saturating_sub(1))),
            _ => Move::of(key, true).map(|m| m.from(selected, len)),
        };
        if let Some(row) = moved {
            self.select_row(row, now);
            return;
        }
        match key.code {
            KeyCode::Esc if typed => {
                self.edit(Input::clear, now);
            }
            KeyCode::Esc => self.close_page(now),
            KeyCode::Left if !typed => self.close_page(now),
            KeyCode::Enter => self.use_row(now),
            KeyCode::Right => {
                if let Some(item) = self.chosen().filter(CatalogItem::is_list) {
                    self.open_list(item, now);
                }
            }
            KeyCode::Tab => {
                if let Some(item) = self.chosen() {
                    if item.is_list() {
                        self.play_item(&item);
                    } else {
                        self.enqueue(&item, now);
                    }
                }
            }
            KeyCode::Char('s') if ctrl => {
                if let Some(item) = self.list_at_hand() {
                    self.shuffle_list(&item);
                }
            }
            KeyCode::Char('r') if ctrl => self.refresh_page(),
            KeyCode::Char(' ') if !typed => self.play_pause(now),
            _ => self.edit(|input| input.handle(key), now),
        }
    }

    /// Change the open page's text with `change`, which says if it did.
    pub(super) fn edit(&mut self, change: impl FnOnce(&mut Input) -> bool, now: Instant) {
        match self.pages.last_mut() {
            Some(Page::Library(Library { filter, selected }))
            | Some(Page::List(List {
                filter, selected, ..
            })) => {
                if change(filter) {
                    *selected = 0;
                }
            }
            Some(Page::Search(search)) => {
                if change(&mut search.input) {
                    search.due = Some(now + SEARCH_DEBOUNCE);
                    search.selected = 0;
                    if search.input.trimmed().is_empty() {
                        search.results.clear();
                        search.shown_query.clear();
                        search.loading = false;
                    }
                }
            }
            _ => return,
        }
        self.page_moved = Some(now);
        self.load_more();
    }

    /// "Your listening" has nothing to type, so the player's keys work.
    fn on_listening_key(&mut self, key: KeyEvent, now: Instant) {
        let len = self.page_len();
        let selected = self.page_selected().unwrap_or(0);
        let turn = match key.code {
            KeyCode::Right | KeyCode::Tab => Some(true),
            KeyCode::Left | KeyCode::BackTab => Some(false),
            _ => None,
        };
        if let Some(forward) = turn {
            if let Some(Page::Listening(l)) = self.pages.last_mut() {
                l.range = l.range.step(forward);
                l.selected = 0;
            }
            self.refresh_listening();
            self.page_moved = Some(now);
            return;
        }
        match key.code {
            KeyCode::Esc | KeyCode::Char('h') => self.close_page(now),
            KeyCode::Enter => self.use_row(now),
            KeyCode::Up | KeyCode::Down | KeyCode::Home | KeyCode::End => {
                if let Some(m) = Move::of(key, true) {
                    self.select_row(m.from(selected, len), now);
                }
            }
            _ => {
                if let Some(key) = crate::tui::bindings::current().translate(key) {
                    self.on_player_key(key, now);
                }
            }
        }
    }

    /// Show another stretch of time on "Your listening".
    pub(super) fn show_range(&mut self, range: Range, now: Instant) {
        if let Some(Page::Listening(l)) = self.pages.last_mut()
            && l.range != range
        {
            l.range = range;
            l.selected = 0;
            self.refresh_listening();
            self.page_moved = Some(now);
        }
    }
}

#[cfg(test)]
mod tests {
    use crossterm::event::Event as TermEvent;

    use super::*;
    use crate::engine::{ConnectionState, Event, PlaybackUpdate, TrackInfo};

    fn app() -> App {
        let mut app = App::new(false, true, true);
        let connected = ConnectionState::Connected {
            username: "me".into(),
        };
        app.on_engine(Event::Connection(connected), Instant::now());
        app.take_effects();
        app
    }

    fn press(app: &mut App, code: KeyCode) {
        press_with(app, code, KeyModifiers::NONE);
    }

    fn press_with(app: &mut App, code: KeyCode, with: KeyModifiers) {
        app.on_terminal(TermEvent::Key(KeyEvent::new(code, with)), Instant::now());
    }

    fn song(n: usize) -> CatalogItem {
        CatalogItem {
            uri: format!("spotify:track:{n}"),
            name: format!("Song {n}"),
            detail: if n == 7 { "أم كلثوم" } else { "Someone" }.into(),
            ..CatalogItem::default()
        }
    }

    fn playlist() -> CatalogItem {
        CatalogItem {
            kind: CatalogKind::Playlist,
            uri: "spotify:playlist:p".into(),
            name: "Mine".into(),
            ..CatalogItem::default()
        }
    }

    fn listing(from: usize, to: usize, next: Option<u32>) -> Listing {
        Listing {
            uri: "spotify:playlist:p".into(),
            items: (from..to).map(song).collect(),
            total: Some(100),
            next,
            ..Listing::default()
        }
    }

    fn commands(app: &mut App) -> Vec<Command> {
        let effects = app.take_effects().into_iter();
        effects
            .filter_map(|e| match e {
                Effect::Engine(command) => Some(command),
                _ => None,
            })
            .collect()
    }

    /// The library with one playlist, opened, with its first 50 songs.
    fn opened() -> App {
        let mut app = app();
        app.on_engine(Event::Playlists(vec![playlist()]), Instant::now());
        press(&mut app, KeyCode::Char('l'));
        app.take_effects();
        press(&mut app, KeyCode::End);
        press(&mut app, KeyCode::Enter);
        let asked = commands(&mut app);
        assert!(
            matches!(&asked[..], [Command::OpenList { item, offset: 0 }] if *item == playlist()),
            "{asked:?}"
        );
        let first = Event::Listing {
            offset: 0,
            listing: listing(0, 50, Some(50)),
        };
        app.on_engine(first, Instant::now());
        app
    }

    #[test]
    fn a_song_plays_inside_its_list() {
        let mut app = opened();
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Enter);
        let effects = app.take_effects();
        let recents = effects.iter().find_map(|e| match e {
            Effect::SaveRecents(lists) => Some(lists.len()),
            _ => None,
        });
        assert_eq!(
            recents,
            Some(1),
            "the list is remembered for the home screen"
        );
        let played = effects.into_iter().find_map(|e| match e {
            Effect::Engine(Command::PlayFrom { list, track, rest }) => Some((list, track, rest)),
            _ => None,
        });
        let (list, track, rest) = played.expect("it plays");
        assert_eq!(list, "spotify:playlist:p");
        assert_eq!(track, "spotify:track:2");
        assert_eq!(rest.len(), 48);
    }

    #[test]
    fn more_songs_load_near_the_end_and_only_once() {
        let mut app = opened();
        assert!(commands(&mut app).is_empty(), "not before they're needed");
        press(&mut app, KeyCode::End);
        press(&mut app, KeyCode::Up);
        let asked = commands(&mut app);
        assert!(
            matches!(&asked[..], [Command::OpenList { offset: 50, .. }]),
            "{asked:?}"
        );
        let rest = Event::Listing {
            offset: 50,
            listing: listing(50, 100, None),
        };
        app.on_engine(rest, Instant::now());
        assert_eq!(app.page_rows().len(), 100);
        press(&mut app, KeyCode::End);
        assert!(commands(&mut app).is_empty(), "that was all of it");
    }

    #[test]
    fn a_failed_load_waits_for_the_person() {
        let mut app = opened();
        press(&mut app, KeyCode::End);
        app.take_effects();
        let failed = Event::ListingFailed {
            uri: "spotify:playlist:p".into(),
            message: "No.".into(),
        };
        app.on_engine(failed, Instant::now());
        press(&mut app, KeyCode::Up);
        assert!(commands(&mut app).is_empty(), "no request after request");
        assert_eq!(app.page_rows().len(), 50, "what's there stays");
        press_with(&mut app, KeyCode::Char('r'), KeyModifiers::CONTROL);
        assert_eq!(commands(&mut app).len(), 1);
    }

    #[test]
    fn filters_keep_each_songs_place() {
        let mut app = opened();
        // Arabic letters are text here, not keys of the player.
        for c in "كلثوم".chars() {
            press(&mut app, KeyCode::Char(c));
        }
        let rows = app.page_rows();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].0, 7);
        // Esc clears the filter first, then goes back a page at a time.
        press(&mut app, KeyCode::Esc);
        assert_eq!(app.page_rows().len(), 50);
        press(&mut app, KeyCode::Esc);
        assert!(matches!(app.page(), Some(Page::Library(_))));
        press(&mut app, KeyCode::Esc);
        assert!(app.page().is_none());
    }

    #[test]
    fn opening_a_list_again_asks_for_nothing() {
        let mut app = opened();
        press(&mut app, KeyCode::Esc);
        app.take_effects();
        press(&mut app, KeyCode::Enter);
        assert!(matches!(app.page(), Some(Page::List(_))));
        assert!(commands(&mut app).is_empty());
    }

    #[test]
    fn the_songs_album_and_artist_open() {
        let mut app = app();
        press(&mut app, KeyCode::Char('a'));
        assert!(app.page().is_none(), "nothing plays, so there's none");
        let track = TrackInfo {
            uri: "spotify:track:x".into(),
            title: "X".into(),
            artists: vec!["Someone".into()],
            artist_uri: Some("spotify:artist:s".into()),
            album: Some("Album".into()),
            album_uri: Some("spotify:album:a".into()),
            ..TrackInfo::default()
        };
        app.on_engine(
            Event::Playback(PlaybackUpdate::Track(track)),
            Instant::now(),
        );
        for (key, uri) in [('a', "spotify:album:a"), ('A', "spotify:artist:s")] {
            press(&mut app, KeyCode::Char(key));
            let Some(Page::List(list)) = app.page() else {
                panic!("{key} opens a list");
            };
            assert_eq!(list.item.uri, uri);
            press(&mut app, KeyCode::Esc);
        }
    }

    #[test]
    fn home_lists_play_with_their_number() {
        let mut app = app();
        app.recents = vec![playlist()];
        press(&mut app, KeyCode::Char('1'));
        let played = commands(&mut app);
        assert!(matches!(&played[..], [Command::PlayUri(uri)] if uri == "spotify:playlist:p"));
    }

    #[test]
    fn your_listening_switches_its_stretch_of_time() {
        let mut app = app();
        app.set_listens(vec![Listen {
            at: chrono::Local::now().timestamp() - 20 * 86_400,
            ms: 60_000,
            uri: "spotify:track:x".into(),
            title: "X".into(),
            ..Listen::default()
        }]);
        press(&mut app, KeyCode::Char('h'));
        let plays = |app: &App| match app.page() {
            Some(Page::Listening(l)) => (l.range, l.stats.plays),
            _ => panic!("the page is open"),
        };
        assert_eq!(plays(&app), (Range::Week, 0));
        press(&mut app, KeyCode::Right);
        assert_eq!(plays(&app), (Range::Month, 1));
        press(&mut app, KeyCode::Char('h'));
        assert!(app.page().is_none());
    }
}
