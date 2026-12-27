//! Lyrics from LRCLIB (<https://lrclib.net>), a free lyrics database that
//! needs no account. Synced (LRC) lyrics are preferred; plain lyrics are
//! the fallback.

use std::{path::Path, time::Duration};

use serde::{Deserialize, Serialize};

use crate::engine::TrackInfo;

const LRCLIB: &str = "https://lrclib.net/api";

fn base() -> String {
    // Debug builds can use a local mock, like the Web API.
    #[cfg(debug_assertions)]
    if let Ok(base) = std::env::var("EMBER_DEV_LRCLIB_BASE") {
        return base;
    }
    LRCLIB.to_owned()
}

/// How long the letters of a line take to settle.
pub const SETTLE_MS: u32 = 800;
/// How long before singing starts again the next line shows up.
pub const BREAK_ENDS_MS: u32 = 4_500;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Lyrics {
    Loading,
    /// Lines with their start time in milliseconds, sorted.
    Synced(Vec<(u32, String)>),
    Plain(Vec<String>),
    Instrumental,
    NotFound,
    /// Lyrics don't apply (podcasts) or couldn't be fetched.
    Unavailable(String),
}

impl Lyrics {
    /// Index of the line being sung at `position_ms`.
    pub fn current_line(lines: &[(u32, String)], position_ms: u32) -> Option<usize> {
        match lines.partition_point(|(t, _)| *t <= position_ms) {
            0 => None,
            n => Some(n - 1),
        }
    }

    /// When each word of line `index` is sung. Lyrics only come timed by
    /// the line, so this spreads a line's words over its time by length, at
    /// no slower than an easy singing pace.
    fn word_times(lines: &[(u32, String)], index: usize) -> impl Iterator<Item = u32> + '_ {
        const PER_LETTER_MS: usize = 105;
        const LINGER_MS: usize = 300;
        let (start, text) = lines
            .get(index)
            .map_or((0, ""), |(at, text)| (*at, text.as_str()));
        let letters = text.chars().count().max(1);
        let until_next = lines
            .get(index + 1)
            .map_or(usize::MAX, |(next, _)| next.saturating_sub(start) as usize);
        let length = (until_next / 10 * 9).min(letters * PER_LETTER_MS + LINGER_MS);
        let mut before = 0;
        text.split_whitespace().map(move |word| {
            let at = start + (length * before / letters) as u32;
            before += word.chars().count() + 1;
            at
        })
    }

    /// How many words of line `index` have been reached at `position_ms`.
    pub fn words_sung(lines: &[(u32, String)], index: usize, position_ms: u32) -> usize {
        Self::word_times(lines, index)
            .take_while(|t| *t <= position_ms)
            .count()
    }

    /// Whether line `index` has no words: a break in the singing.
    pub fn is_rest(lines: &[(u32, String)], index: usize) -> bool {
        lines
            .get(index)
            .is_none_or(|(_, words)| !words.chars().any(char::is_alphanumeric))
    }

    /// Whether letters are shuffling at `position_ms`: just after a line
    /// starts, when the ones to come settle, and before singing starts
    /// again after a break.
    pub fn shuffling(lines: &[(u32, String)], position_ms: u32) -> bool {
        let line = Self::current_line(lines, position_ms);
        let start = line.map_or(0, |i| lines[i].0);
        let next = line.map_or(0, |i| i + 1);
        position_ms - start < SETTLE_MS
            || (line.is_none_or(|i| Self::is_rest(lines, i))
                && lines
                    .get(next)
                    .is_some_and(|(at, _)| at.saturating_sub(position_ms) < BREAK_ENDS_MS))
    }

    /// When the next word or line starts after `position_ms`.
    pub fn next_change(lines: &[(u32, String)], position_ms: u32) -> Option<u32> {
        let line = Self::current_line(lines, position_ms);
        line.and_then(|i| Self::word_times(lines, i).find(|t| *t > position_ms))
            .or_else(|| lines.iter().map(|(t, _)| *t).find(|t| *t > position_ms))
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    #[serde(default)]
    instrumental: bool,
    #[serde(default)]
    plain_lyrics: Option<String>,
    #[serde(default)]
    synced_lyrics: Option<String>,
}

impl Record {
    fn into_lyrics(self) -> Option<Lyrics> {
        if let Some(synced) = self.synced_lyrics.as_deref().map(parse_lrc)
            && !synced.is_empty()
        {
            return Some(Lyrics::Synced(synced));
        }
        if let Some(plain) = self.plain_lyrics.filter(|p| !p.trim().is_empty()) {
            return Some(Lyrics::Plain(plain.lines().map(str::to_owned).collect()));
        }
        self.instrumental.then_some(Lyrics::Instrumental)
    }
}

/// Lyrics for a track: the ones kept in `dir`, so they work offline, or
/// looked up. Never fails: problems become [`Lyrics::Unavailable`] with a
/// short reason.
pub async fn fetch(http: &reqwest::Client, track: &TrackInfo, dir: &Path) -> Lyrics {
    let name: String = track
        .uri
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let path = dir.join(format!("{name}.json"));
    if let Ok(kept) = tokio::fs::read(&path).await
        && let Ok(lyrics) = serde_json::from_slice(&kept)
    {
        return lyrics;
    }
    let lyrics = find(http, track).await;
    // "Not found" may change: someone may add them tomorrow.
    if matches!(
        lyrics,
        Lyrics::Synced(_) | Lyrics::Plain(_) | Lyrics::Instrumental
    ) && let Ok(text) = serde_json::to_vec(&lyrics)
    {
        let part = path.with_extension("part");
        let kept = async {
            tokio::fs::create_dir_all(dir).await?;
            tokio::fs::write(&part, text).await?;
            tokio::fs::rename(&part, &path).await
        };
        if let Err(e) = kept.await {
            log::debug!("could not keep lyrics: {e}");
        }
    }
    lyrics
}

async fn find(http: &reqwest::Client, track: &TrackInfo) -> Lyrics {
    if track.uri.starts_with("spotify:episode:") {
        return Lyrics::Unavailable("Podcasts don't have lyrics.".into());
    }
    match lookup(http, track).await {
        Ok(Some(lyrics)) => lyrics,
        Ok(None) => Lyrics::NotFound,
        Err(e) => {
            log::debug!("lyrics lookup failed: {e}");
            Lyrics::Unavailable("Couldn't reach the lyrics service.".into())
        }
    }
}

async fn lookup(http: &reqwest::Client, track: &TrackInfo) -> reqwest::Result<Option<Lyrics>> {
    let base = base();
    let artist = track.artists.first().cloned().unwrap_or_default();
    let mut exact = vec![
        ("track_name", track.title.clone()),
        ("artist_name", artist.clone()),
        ("duration", (track.duration_ms / 1000).to_string()),
    ];
    if let Some(album) = &track.album {
        exact.push(("album_name", album.clone()));
    }
    let response = http
        .get(format!("{base}/get"))
        .query(&exact)
        .timeout(Duration::from_secs(8))
        .send()
        .await?;
    if response.status().is_success()
        && let Some(lyrics) = response.json::<Record>().await?.into_lyrics()
    {
        return Ok(Some(lyrics));
    }

    // No exact match (often a different album or a remaster): search instead,
    // preferring synced results whose length is close.
    let results: Vec<SearchRecord> = http
        .get(format!("{base}/search"))
        .query(&[
            ("track_name", track.title.as_str()),
            ("artist_name", &artist),
        ])
        .timeout(Duration::from_secs(8))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(pick(results, track.duration_ms))
}

#[derive(Debug, Deserialize)]
struct SearchRecord {
    #[serde(default)]
    duration: Option<f64>,
    #[serde(flatten)]
    record: Record,
}

fn pick(results: Vec<SearchRecord>, duration_ms: u32) -> Option<Lyrics> {
    let target = f64::from(duration_ms) / 1000.0;
    let close = |r: &SearchRecord| r.duration.is_none_or(|d| (d - target).abs() <= 5.0);
    let (synced, rest): (Vec<_>, Vec<_>) = results
        .into_iter()
        .filter(close)
        .partition(|r| r.record.synced_lyrics.is_some());
    synced
        .into_iter()
        .chain(rest)
        .find_map(|r| r.record.into_lyrics())
}

/// Parse LRC text: `[mm:ss.xx] words`, possibly several timestamps per line.
/// Metadata tags such as `[ar: …]` are skipped.
pub fn parse_lrc(text: &str) -> Vec<(u32, String)> {
    let mut lines = Vec::new();
    for raw in text.lines() {
        let mut rest = raw.trim();
        let mut stamps = Vec::new();
        while let Some(tag) = rest.strip_prefix('[') {
            let Some(end) = tag.find(']') else { break };
            match parse_timestamp(&tag[..end]) {
                Some(ms) => stamps.push(ms),
                None => break,
            }
            rest = tag[end + 1..].trim_start();
        }
        let words = rest.trim();
        let words = if words.is_empty() { "♪" } else { words };
        lines.extend(stamps.into_iter().map(|ms| (ms, words.to_owned())));
    }
    lines.sort_by_key(|(ms, _)| *ms);
    lines
}

/// `mm:ss`, `mm:ss.x`, `mm:ss.xx` or `mm:ss.xxx` to milliseconds.
fn parse_timestamp(tag: &str) -> Option<u32> {
    let (minutes, seconds) = tag.split_once(':')?;
    let minutes: u32 = minutes.trim().parse().ok()?;
    let (secs, fraction) = seconds.split_once(['.', ':']).unwrap_or((seconds, ""));
    let secs: u32 = secs.trim().parse().ok()?;
    if secs >= 60 || !fraction.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let fraction_ms = match fraction.len() {
        0 => 0,
        1 => fraction.parse::<u32>().ok()? * 100,
        2 => fraction.parse::<u32>().ok()? * 10,
        _ => fraction.get(..3)?.parse::<u32>().ok()?,
    };
    Some(minutes * 60_000 + secs * 1000 + fraction_ms)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_light_up_one_by_one() {
        let lines = vec![
            (1_000, "one two three".to_owned()),
            (4_000, "four".to_owned()),
        ];
        assert_eq!(Lyrics::words_sung(&lines, 0, 1_000), 1);
        assert_eq!(Lyrics::words_sung(&lines, 0, 3_900), 3);
        let next = Lyrics::next_change(&lines, 1_000).unwrap();
        assert!((1_001..4_000).contains(&next));
        assert_eq!(Lyrics::words_sung(&lines, 0, next), 2);
        assert_eq!(Lyrics::next_change(&lines, 3_900), Some(4_000));
        assert_eq!(Lyrics::next_change(&lines, 9_000), None);
    }

    #[test]
    fn letters_shuffle_around_a_lines_start_and_before_singing_resumes() {
        let lines = vec![
            (10_000, "one".to_owned()),
            (14_000, "♪".to_owned()),
            (30_000, "two".to_owned()),
        ];
        let at = |ms| Lyrics::shuffling(&lines, ms);
        assert!(!at(3_000) && at(8_000), "the first line shows up in time");
        assert!(at(10_100) && !at(12_000));
        assert!(!at(20_000) && at(28_000));
        assert!(Lyrics::is_rest(&lines, 1) && !Lyrics::is_rest(&lines, 0));
        assert!(!at(40_000));
    }

    #[test]
    fn parses_lrc() {
        let text =
            "[ar: Someone]\n[00:01.50] Hello\n[00:03.00][00:10.250]Again\n[00:05.00]\nno tag";
        assert_eq!(
            parse_lrc(text),
            vec![
                (1500, "Hello".into()),
                (3000, "Again".into()),
                (5000, "♪".into()),
                (10250, "Again".into()),
            ]
        );
    }

    #[test]
    fn timestamps() {
        assert_eq!(parse_timestamp("01:02"), Some(62_000));
        assert_eq!(parse_timestamp("01:02.3"), Some(62_300));
        assert_eq!(parse_timestamp("1:02.34"), Some(62_340));
        assert_eq!(parse_timestamp("01:02.345"), Some(62_345));
        assert_eq!(parse_timestamp("ar: x"), None);
        assert_eq!(parse_timestamp("00:75"), None);
    }

    #[test]
    fn current_line_follows_position() {
        let lines = vec![
            (1000, "a".to_owned()),
            (2000, "b".into()),
            (3000, "c".into()),
        ];
        assert_eq!(Lyrics::current_line(&lines, 0), None);
        assert_eq!(Lyrics::current_line(&lines, 1000), Some(0));
        assert_eq!(Lyrics::current_line(&lines, 2500), Some(1));
        assert_eq!(Lyrics::current_line(&lines, 9000), Some(2));
    }

    #[test]
    fn prefers_synced_results_of_the_right_length() {
        let results: Vec<SearchRecord> = serde_json::from_str(
            r#"[
                {"duration": 300, "syncedLyrics": "[00:01.00]wrong length"},
                {"duration": 181, "plainLyrics": "plain"},
                {"duration": 180, "syncedLyrics": "[00:01.00]right"}
            ]"#,
        )
        .unwrap();
        assert_eq!(
            pick(results, 180_000),
            Some(Lyrics::Synced(vec![(1000, "right".into())]))
        );
    }

    #[test]
    fn instrumental_and_empty_records() {
        let r: Record = serde_json::from_str(r#"{"instrumental": true}"#).unwrap();
        assert_eq!(r.into_lyrics(), Some(Lyrics::Instrumental));
        let r: Record = serde_json::from_str(r#"{"plainLyrics": "  "}"#).unwrap();
        assert_eq!(r.into_lyrics(), None);
    }
}
