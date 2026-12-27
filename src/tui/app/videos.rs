//! The looping video of the song that plays: when to ask for it, and what
//! to show meanwhile (the cover).

use std::time::Instant;

use ratatui::layout::Size;

use super::{App, Effect, LOOK_FADE};
use crate::{
    engine::{Command, videos::Video},
    tui::{look::Look, media::Picture},
};

/// The video of the song that plays, as far as it has come.
#[derive(Default)]
pub struct VideoState {
    pub uri: String,
    /// Where it is, once Spotify has said.
    url: Option<String>,
    /// Its pictures, for a size in cells.
    pictures: Option<(Size, Vec<Picture>)>,
    /// The size being made.
    pending: Option<Size>,
    /// It couldn't be downloaded or decoded.
    broken: bool,
}

/// A video to download and cut to a size in cells.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoJob {
    pub url: String,
    pub size: Size,
}

impl App {
    /// Whether this theme, in this terminal, has a place for videos.
    /// Sixel and iTerm2 would have to send every picture again on every
    /// turn, so those keep the cover.
    fn has_video_place(&self) -> bool {
        self.covers_enabled
            && !self.cover_blocks_overlays
            && !matches!(self.look, Look::Vinyl | Look::Cassette | Look::Focus)
    }

    /// Ask for the video of the song that plays, unless it's been done.
    pub(super) fn want_video(&mut self) {
        let track = self.playback.track.as_ref().map(|t| t.uri.clone());
        if self.video.as_ref().map(|v| &v.uri) != track.as_ref() {
            self.video = None;
        }
        let Some(uri) = track.filter(|u| u.starts_with("spotify:track:")) else {
            return;
        };
        if self.video.is_none() && self.videos_on && self.has_video_place() && self.is_connected() {
            self.command(Command::LoadVideo(uri.clone()));
            self.video = Some(VideoState {
                uri,
                ..VideoState::default()
            });
        }
    }

    pub(super) fn on_video(&mut self, uri: &str, video: Video, now: Instant) {
        let Some(state) = self.video.as_mut().filter(|v| v.uri == uri) else {
            return;
        };
        match video {
            Video::At(url) => state.url = Some(url),
            Video::None | Video::Failed => {}
            Video::NeedsSignIn => {
                if !self.video_sign_in_shown {
                    self.video_sign_in_shown = true;
                    self.info(
                        "Songs can play their short videos here. Press E and sign in once to \
                         turn that on."
                            .into(),
                        now,
                    );
                }
            }
        }
    }

    /// The video's pictures, when there are some that fit in `room`.
    pub fn video_pictures(&self, room: Size) -> Option<&[Picture]> {
        let (size, pictures) = self.shown_video()?.pictures.as_ref()?;
        (size.width <= room.width && size.height <= room.height).then_some(pictures.as_slice())
    }

    fn shown_video(&self) -> Option<&VideoState> {
        self.video
            .as_ref()
            .filter(|_| self.videos_on && self.has_video_place())
    }

    /// Whether a video plays now, whatever its size.
    pub fn has_video(&self) -> bool {
        self.shown_video().is_some_and(|v| v.pictures.is_some())
    }

    /// Whether this song has one, on screen or on its way.
    pub fn expects_video(&self) -> bool {
        self.shown_video()
            .is_some_and(|v| v.url.is_some() && !v.broken)
    }

    /// After drawing: the video to make at the size the view asked for.
    pub fn wanted_video(&mut self) -> Option<VideoJob> {
        let size = self.hits.video?;
        let state = self.video.as_mut()?;
        let have = state.pictures.as_ref().map(|(s, _)| *s);
        // One at a time: while a window is being resized only the last size
        // matters.
        if state.broken || state.pending.is_some() || have == Some(size) {
            return None;
        }
        let url = state.url.clone()?;
        state.pending = Some(size);
        Some(VideoJob { url, size })
    }

    pub(super) fn on_video_loaded(&mut self, job: VideoJob, pictures: Vec<Picture>, now: Instant) {
        let Some(state) = self
            .video
            .as_mut()
            .filter(|v| v.url.as_ref() == Some(&job.url))
        else {
            return;
        };
        state.pending = None;
        if pictures.is_empty() {
            state.broken = true;
            return;
        }
        let first = state.pictures.is_none();
        state.pictures = Some((job.size, pictures));
        // The cover makes way: the layout changes with it.
        if first && self.pages.is_empty() && self.fade_in_level(now).is_none() {
            self.fade_in = Some((now, LOOK_FADE));
        }
    }

    pub(super) fn toggle_videos(&mut self, now: Instant) {
        self.videos_on = !self.videos_on;
        self.effects.push(Effect::SaveVideos(self.videos_on));
        self.fade_in = Some((now, LOOK_FADE));
        let text = if !self.videos_on {
            "Song videos are off."
        } else if self.cover_blocks_overlays || !self.covers_enabled {
            "Song videos are on, but this terminal can't show them. Ghostty and kitty can."
        } else if !self.has_video_place() {
            "Song videos are on. They show in every theme but Vinyl, Cassette and Focus."
        } else {
            "Song videos are on. Not every song has one."
        };
        self.info(text.into(), now);
        self.want_video();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        engine::{ConnectionState, Event, PlaybackUpdate, TrackInfo},
        tui::media::{Loaded, test_picture},
    };

    const SONG: &str = "spotify:track:a";
    const ROOM: Size = Size::new(30, 26);

    fn play(app: &mut App, uri: &str) -> usize {
        let track = TrackInfo {
            uri: uri.into(),
            title: "Song".into(),
            duration_ms: 200_000,
            ..TrackInfo::default()
        };
        app.on_engine(
            Event::Playback(PlaybackUpdate::Track(track)),
            Instant::now(),
        );
        let asked = |e: &Effect| matches!(e, Effect::Engine(Command::LoadVideo(_)));
        app.take_effects().iter().filter(|e| asked(e)).count()
    }

    fn app() -> App {
        let mut app = App::new(true, true, true);
        let connected = ConnectionState::Connected {
            username: "me".into(),
        };
        app.on_engine(Event::Connection(connected), Instant::now());
        app.look = Look::Valley;
        app
    }

    fn answer(app: &mut App, uri: &str, video: Video) {
        let uri = uri.into();
        app.on_engine(Event::Video { uri, video }, Instant::now());
    }

    #[test]
    fn a_video_is_asked_for_once_a_song_and_then_shown() {
        let mut app = app();
        assert_eq!(play(&mut app, SONG), 1);
        assert_eq!(play(&mut app, SONG), 0);
        assert!(!app.expects_video());
        // An answer about another song is too late.
        answer(&mut app, "spotify:track:b", Video::At("https://b".into()));
        assert!(!app.expects_video());

        answer(&mut app, SONG, Video::At("https://a".into()));
        assert!(app.expects_video() && !app.has_video());
        app.hits.video = Some(ROOM);
        let job = app.wanted_video().expect("it's downloaded");
        assert!(app.wanted_video().is_none(), "once");
        let pictures = vec![test_picture()];
        app.on_loaded(Loaded::Video { job, pictures }, Instant::now());
        assert!(app.has_video());
        assert!(app.video_pictures(ROOM).is_some());
        assert!(app.video_pictures(Size::new(10, 10)).is_none(), "too big");

        assert_eq!(play(&mut app, "spotify:track:b"), 1);
        assert!(!app.has_video(), "the next song starts with its cover");
    }

    #[test]
    fn a_broken_video_leaves_the_cover() {
        let mut app = app();
        play(&mut app, SONG);
        answer(&mut app, SONG, Video::At("https://a".into()));
        app.hits.video = Some(ROOM);
        let job = app.wanted_video().unwrap();
        let pictures = Vec::new();
        app.on_loaded(Loaded::Video { job, pictures }, Instant::now());
        assert!(!app.expects_video());
        assert!(app.wanted_video().is_none(), "not tried again and again");
    }

    #[test]
    fn nothing_is_asked_where_videos_cant_show() {
        let mut off = app();
        off.videos_on = false;
        assert_eq!(play(&mut off, SONG), 0);
        let mut vinyl = app();
        vinyl.look = Look::Vinyl;
        assert_eq!(play(&mut vinyl, SONG), 0);
        let mut sixel = app();
        sixel.cover_blocks_overlays = true;
        assert_eq!(play(&mut sixel, SONG), 0);
    }
}
