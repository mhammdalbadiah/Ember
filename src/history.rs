//! What was listened to in Ember, kept on this computer only: one line of
//! JSON a song in `history.jsonl`. The "Your listening" page is made from it.

use std::{
    collections::{HashMap, HashSet},
    io::Write,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use chrono::{DateTime, Datelike, Days, NaiveDate, TimeZone, Timelike};
use serde::{Deserialize, Serialize};

use crate::engine::TrackInfo;

/// A song counts once it was heard this long, or half of it if it's shorter.
const COUNTS_AFTER_MS: u64 = 30_000;
/// The longest gap between two looks at the player that still counts as
/// listening: past it, the computer was asleep.
const MAX_STEP: Duration = Duration::from_secs(5);

/// One song that was listened to.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Listen {
    /// When it started, in Unix seconds.
    pub at: i64,
    /// How long it was heard.
    pub ms: u64,
    pub uri: String,
    pub title: String,
    pub artist: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub artist_uri: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub album: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub album_uri: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub art: Option<String>,
}

impl Listen {
    pub fn new(track: &TrackInfo, at: i64, ms: u64) -> Self {
        Self {
            at,
            ms,
            uri: track.uri.clone(),
            title: track.title.clone(),
            artist: track.artists.first().cloned().unwrap_or_default(),
            artist_uri: track.artist_uri.clone(),
            album: track.album.clone(),
            album_uri: track.album_uri.clone(),
            art: track.art_url.clone(),
        }
    }
}

/// Follows what plays and reports each song when it's over. No I/O.
#[derive(Debug, Default)]
pub struct Recorder {
    current: Option<Play>,
}

#[derive(Debug)]
struct Play {
    track: TrackInfo,
    started: i64,
    heard_ms: u64,
    seen: Instant,
    position: u32,
    playing: bool,
}

impl Play {
    fn finish(self) -> Option<Listen> {
        let half = u64::from(self.track.duration_ms) / 2;
        let needed = if half == 0 {
            COUNTS_AFTER_MS
        } else {
            half.min(COUNTS_AFTER_MS)
        };
        (self.heard_ms >= needed).then(|| Listen::new(&self.track, self.started, self.heard_ms))
    }
}

impl Recorder {
    /// Look at the player now. Returns the song that just ended, if it
    /// was heard long enough to count.
    pub fn observe(
        &mut self,
        track: Option<&TrackInfo>,
        playing: bool,
        position: u32,
        now: Instant,
        unix_now: i64,
    ) -> Option<Listen> {
        if let Some(play) = &mut self.current
            && play.playing
        {
            let step = now.saturating_duration_since(play.seen);
            // The last moments of a song count too, but not a long sleep.
            play.heard_ms += step.min(MAX_STEP).as_millis() as u64;
        }
        let same = self.current.as_ref().is_some_and(|p| {
            // The same song from the start again is a new listen.
            let restarted = p.position > position + 10_000 && position < 5_000;
            track.is_some_and(|t| t.uri == p.track.uri) && !restarted
        });
        let over = if same {
            None
        } else {
            let over = self.finish();
            self.current = track.map(|track| Play {
                track: track.clone(),
                started: unix_now,
                heard_ms: 0,
                seen: now,
                position,
                playing,
            });
            over
        };
        if let Some(play) = &mut self.current {
            play.seen = now;
            play.position = position;
            play.playing = playing;
        }
        over
    }

    /// The song playing now, as far as it was heard. For quitting.
    pub fn finish(&mut self) -> Option<Listen> {
        self.current.take().and_then(Play::finish)
    }
}

/// Read the history, oldest first. Lines that can't be read (a crash in
/// the middle of one, an edit by hand) are left out.
pub fn load(path: &Path) -> Vec<Listen> {
    let Ok(text) = std::fs::read(path) else {
        return Vec::new();
    };
    let mut listens: Vec<Listen> = text
        .split(|b| *b == b'\n')
        .filter_map(|line| serde_json::from_slice(line).ok())
        .filter(|l: &Listen| !l.uri.is_empty())
        .collect();
    listens.sort_by_key(|l| l.at);
    listens
}

/// Add songs to the file.
pub fn append(path: &Path, listens: &[Listen]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut text = Vec::new();
    // On a line of its own even after a line that was cut short.
    if ends_mid_line(path) {
        text.push(b'\n');
    }
    for listen in listens {
        serde_json::to_writer(&mut text, listen)?;
        text.push(b'\n');
    }
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?
        .write_all(&text)
}

fn ends_mid_line(path: &Path) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let last = || -> std::io::Result<u8> {
        let mut file = std::fs::File::open(path)?;
        file.seek(SeekFrom::End(-1))?;
        let mut byte = [0];
        file.read_exact(&mut byte)?;
        Ok(byte[0])
    };
    last().is_ok_and(|b| b != b'\n')
}

/// Where the history goes, or nowhere when it's switched off.
#[derive(Debug, Clone)]
pub struct Store {
    path: Option<PathBuf>,
}

impl Store {
    pub fn new(path: PathBuf, on: bool) -> Self {
        Self {
            path: on.then_some(path),
        }
    }

    pub fn is_on(&self) -> bool {
        self.path.is_some()
    }

    pub fn load(&self) -> Vec<Listen> {
        self.path.as_deref().map(load).unwrap_or_default()
    }

    pub fn append(&self, listens: &[Listen]) {
        if let Some(path) = &self.path
            && let Err(e) = append(path, listens)
        {
            log::warn!("could not save the listening history: {e}");
        }
    }
}

/// The stretch of time the page shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Range {
    #[default]
    Week,
    Month,
    Year,
    All,
}

impl Range {
    pub const ALL: [Range; 4] = [Range::Week, Range::Month, Range::Year, Range::All];

    pub fn name(self) -> &'static str {
        match self {
            Range::Week => "7 days",
            Range::Month => "30 days",
            Range::Year => "a year",
            Range::All => "all time",
        }
    }

    /// Days it covers, today included.
    fn days(self) -> Option<u64> {
        match self {
            Range::Week => Some(7),
            Range::Month => Some(30),
            Range::Year => Some(365),
            Range::All => None,
        }
    }

    /// The next one, or the one before, going round.
    pub fn step(self, forward: bool) -> Range {
        let at = Self::ALL.iter().position(|r| *r == self).unwrap_or(0);
        let n = Self::ALL.len();
        Self::ALL[(at + if forward { 1 } else { n - 1 }) % n]
    }
}

/// Something listened to, added up.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Top {
    pub name: String,
    /// A song's artist.
    pub detail: String,
    pub ms: u64,
    pub plays: u32,
    /// The song or the artist.
    pub uri: Option<String>,
    pub art: Option<String>,
}

/// The listening of a stretch of time, added up.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Stats {
    pub total_ms: u64,
    /// The same stretch of time before it, when there is anything to compare.
    pub before_ms: Option<u64>,
    pub plays: u32,
    pub songs: Vec<Top>,
    pub artists: Vec<Top>,
    /// How many different artists.
    pub artist_count: usize,
    /// Listening by the hour of the day.
    pub hours: [u64; 24],
    /// Listening day by day, oldest first, up to today.
    pub days: Vec<(NaiveDate, u64)>,
    /// Days in a row with music, up to today.
    pub streak: u32,
    pub today_ms: u64,
}

impl Stats {
    /// The day with the most music.
    pub fn best_day(&self) -> Option<(NaiveDate, u64)> {
        let best = self.days.iter().copied().max_by_key(|(_, ms)| *ms)?;
        (best.1 > 0).then_some(best)
    }

    /// The hour with the most music.
    pub fn best_hour(&self) -> Option<u32> {
        let (hour, ms) = (0..24).zip(self.hours).max_by_key(|(_, ms)| *ms)?;
        (ms > 0).then_some(hour)
    }
}

/// The most songs and artists listed.
const TOP: usize = 10;

/// Add up `listens` over `range`, up to `now`.
pub fn stats<Z: TimeZone>(listens: &[Listen], range: Range, now: &DateTime<Z>) -> Stats {
    let tz = now.timezone();
    let today = now.date_naive();
    let local = |l: &Listen| tz.timestamp_opt(l.at, 0).earliest();
    let first = match range.days() {
        Some(days) => today.checked_sub_days(Days::new(days - 1)),
        None => listens.first().and_then(local).map(|t| t.date_naive()),
    }
    .unwrap_or(today)
    .min(today);
    let earlier = range
        .days()
        .and_then(|days| first.checked_sub_days(Days::new(days)));

    let mut stats = Stats::default();
    let mut per_day: HashMap<NaiveDate, u64> = HashMap::new();
    let mut heard_on: HashSet<NaiveDate> = HashSet::new();
    let mut songs: HashMap<&str, Top> = HashMap::new();
    let mut artists: HashMap<&str, Top> = HashMap::new();
    let mut before = 0;
    for listen in listens {
        let Some(at) = local(listen) else { continue };
        let day = at.date_naive();
        heard_on.insert(day);
        if day == today {
            stats.today_ms += listen.ms;
        }
        if earlier.is_some_and(|from| day >= from && day < first) {
            before += listen.ms;
        }
        if day < first || day > today {
            continue;
        }
        stats.total_ms += listen.ms;
        stats.plays += 1;
        stats.hours[at.hour() as usize % 24] += listen.ms;
        *per_day.entry(day).or_default() += listen.ms;
        let song = songs.entry(&listen.uri).or_insert_with(|| Top {
            name: listen.title.clone(),
            detail: listen.artist.clone(),
            uri: Some(listen.uri.clone()),
            ..Top::default()
        });
        song.ms += listen.ms;
        song.plays += 1;
        song.art = listen.art.clone().or(song.art.take());
        if !listen.artist.is_empty() {
            let artist = artists.entry(&listen.artist).or_insert_with(|| Top {
                name: listen.artist.clone(),
                ..Top::default()
            });
            artist.ms += listen.ms;
            artist.plays += 1;
            artist.uri = listen.artist_uri.clone().or(artist.uri.take());
        }
    }
    stats.before_ms = (before > 0).then_some(before);
    stats.artist_count = artists.len();
    stats.songs = ranked(songs, |t| u64::from(t.plays));
    stats.artists = ranked(artists, |t| t.ms);
    stats.days = first
        .iter_days()
        .take_while(|d| *d <= today)
        .map(|d| (d, per_day.get(&d).copied().unwrap_or(0)))
        .collect();
    // Today may still be quiet: the streak then counts up to yesterday.
    let mut day = Some(today).filter(|d| heard_on.contains(d));
    day = day.or_else(|| today.pred_opt());
    while let Some(d) = day.filter(|d| heard_on.contains(d)) {
        stats.streak += 1;
        day = d.pred_opt();
    }
    stats
}

/// The biggest by `by`, then by time heard, then by name so that the order
/// never changes from one look to the next.
fn ranked(all: HashMap<&str, Top>, by: impl Fn(&Top) -> u64) -> Vec<Top> {
    let mut all: Vec<Top> = all.into_values().collect();
    all.sort_by(|a, b| {
        (by(b), b.ms)
            .cmp(&(by(a), a.ms))
            .then_with(|| a.name.cmp(&b.name))
    });
    all.truncate(TOP);
    all
}

/// "12 h 40 min", "7 min".
pub fn length(ms: u64) -> String {
    let minutes = (ms + 30_000) / 60_000;
    match (minutes / 60, minutes % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

/// "Fri 26 Dec".
pub fn day_name(day: NaiveDate) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    format!(
        "{} {} {}",
        day.weekday(),
        day.day(),
        MONTHS[day.month0() as usize % 12]
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;

    fn track(uri: &str) -> TrackInfo {
        TrackInfo {
            uri: uri.into(),
            title: uri.to_uppercase(),
            artists: vec!["Artist".into()],
            duration_ms: 200_000,
            ..TrackInfo::default()
        }
    }

    /// Play `uri` for `secs`, looking once a second.
    fn play(r: &mut Recorder, uri: &str, from: &mut Instant, secs: u32) -> Vec<Listen> {
        let mut out = Vec::new();
        for s in 0..secs {
            out.extend(r.observe(Some(&track(uri)), true, s * 1000, *from, 1000));
            *from += Duration::from_secs(1);
        }
        out
    }

    #[test]
    fn a_song_counts_once_it_was_heard_for_a_while() {
        let mut r = Recorder::default();
        let mut now = Instant::now();
        assert!(play(&mut r, "a", &mut now, 40).is_empty());
        let over = play(&mut r, "b", &mut now, 5);
        assert_eq!(over.len(), 1);
        assert_eq!((over[0].uri.as_str(), over[0].ms), ("a", 40_000));
        // Skipped after five seconds: doesn't count.
        assert!(play(&mut r, "c", &mut now, 50).is_empty());
        assert_eq!(r.finish().map(|l| l.uri), Some("c".into()));
        assert_eq!(r.finish(), None);
    }

    #[test]
    fn pauses_and_sleep_dont_count_but_repeats_do() {
        let mut r = Recorder::default();
        let mut now = Instant::now();
        play(&mut r, "a", &mut now, 40);
        r.observe(Some(&track("a")), false, 40_000, now, 0);
        now += Duration::from_secs(3600);
        r.observe(Some(&track("a")), true, 40_000, now, 0);
        now += Duration::from_secs(3600);
        r.observe(Some(&track("a")), true, 45_000, now, 0);
        let over = play(&mut r, "a", &mut now, 40);
        assert_eq!(over.len(), 1, "from the start again");
        assert!(over[0].ms <= 50_000, "{}", over[0].ms);
    }

    #[test]
    fn the_file_survives_a_broken_line() {
        let dir = std::env::temp_dir().join(format!("ember-history-{}", std::process::id()));
        let path = dir.join("history.jsonl");
        let one = Listen::new(&track("a"), 10, 1);
        let two = Listen::new(&track("b"), 5, 1);
        append(&path, std::slice::from_ref(&one)).unwrap();
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        file.write_all(b"{\"at\": 12, \"ur").unwrap();
        append(&path, std::slice::from_ref(&two)).unwrap();
        assert_eq!(load(&path), [two, one]);
        assert!(load(&dir.join("nothing")).is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn adds_up_a_week() {
        let tz = FixedOffset::east_opt(3 * 3600).unwrap();
        // A Sunday, 01:00 local time: 22:00 on Saturday in UTC.
        let now = tz.with_ymd_and_hms(2026, 12, 27, 1, 0, 0).unwrap();
        let at = |days: i64, uri: &str, artist: &str| Listen {
            at: now.timestamp() - days * 86_400,
            ms: 60_000,
            uri: uri.into(),
            title: uri.into(),
            artist: artist.into(),
            ..Listen::default()
        };
        let listens = [
            at(9, "old", "X"),
            at(3, "a", "A"),
            at(2, "a", "A"),
            at(1, "b", "B"),
            at(1, "b", "B"),
            at(1, "b", "B"),
        ];
        let s = stats(&listens, Range::Week, &now);
        assert_eq!((s.plays, s.total_ms), (5, 300_000));
        assert_eq!(s.before_ms, Some(60_000));
        assert_eq!(s.days.len(), 7);
        assert_eq!(s.days[5].1, 180_000);
        assert_eq!(s.streak, 3, "today is still quiet");
        assert_eq!(s.today_ms, 0);
        assert_eq!(s.songs[0].name, "b");
        assert_eq!((s.songs[0].plays, s.artist_count), (3, 2));
        assert_eq!(s.best_hour(), Some(1), "in local time");
        assert_eq!(s.best_day().unwrap().0, s.days[5].0);
        assert_eq!(stats(&listens, Range::All, &now).days.len(), 10);
        assert_eq!(stats(&[], Range::All, &now).days.len(), 1);
        assert_eq!(stats(&[], Range::Week, &now).best_day(), None);
    }

    #[test]
    fn lengths_and_days_read_well() {
        assert_eq!(length(0), "0 min");
        assert_eq!(length(7 * 60_000), "7 min");
        assert_eq!(length(120 * 60_000), "2 h");
        assert_eq!(length(760 * 60_000), "12 h 40 min");
        assert_eq!(
            day_name(NaiveDate::from_ymd_opt(2026, 12, 25).unwrap()),
            "Fri 25 Dec"
        );
    }
}
