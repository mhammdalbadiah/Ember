//! MPRIS on Linux: the media widget in GNOME, KDE and others, `playerctl`,
//! and the media keys the desktop passes to the playing app.
//!
//! When the official Spotify app on this computer is what plays, it is in
//! the widget already, so Ember stays out of it rather than showing the
//! same song twice. Ember appears when its own speaker plays, or when the
//! music plays somewhere without a Spotify app here (a phone, a speaker).

use std::{collections::HashMap, time::Duration, time::Instant};

use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use zbus::{
    Connection, fdo, interface,
    names::BusName,
    object_server::{InterfaceRef, SignalEmitter},
    zvariant::{ObjectPath, Value},
};

use super::{Control, State, Status};
use crate::engine::Repeat;

const PATH: &str = "/org/mpris/MediaPlayer2";
const NAME: &str = "org.mpris.MediaPlayer2.ember";
const SPOTIFY: &str = "org.mpris.MediaPlayer2.spotify";
const NO_TRACK: &str = "/org/mpris/MediaPlayer2/TrackList/NoTrack";
/// How often to look whether the Spotify app is on the bus.
const CHECK_EVERY: Duration = Duration::from_secs(10);

pub async fn serve(mut states: UnboundedReceiver<State>, controls: UnboundedSender<Control>) {
    let conn = match Connection::session().await {
        Ok(conn) => conn,
        Err(e) => {
            log::info!("media controls off: no session bus ({e})");
            return;
        }
    };
    let player = Player {
        state: None,
        controls,
    };
    let server = conn.object_server();
    if let Err(e) = server.at(PATH, Root).await {
        log::warn!("media controls off: {e}");
        return;
    }
    if let Err(e) = server.at(PATH, player).await {
        log::warn!("media controls off: {e}");
        return;
    }
    let Ok(iface) = server.interface::<_, Player>(PATH).await else {
        return;
    };
    let bus = fdo::DBusProxy::new(&conn).await.ok();
    let spotify_running = async || match &bus {
        Some(bus) => {
            let spotify = BusName::try_from(SPOTIFY).expect("valid name");
            bus.name_has_owner(spotify).await.unwrap_or(false)
        }
        None => false,
    };
    let mut name: Option<String> = None;
    let mut spotify_here = spotify_running().await;
    let mut check = tokio::time::interval(CHECK_EVERY);
    check.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    loop {
        tokio::select! {
            state = states.recv() => match state {
                Some(state) => update(&iface, state).await,
                None => break,
            },
            _ = check.tick() => spotify_here = spotify_running().await,
        }
        let wanted = {
            let player = iface.get().await;
            player
                .state
                .as_ref()
                .is_some_and(|s| s.song.is_some() && (s.ember_plays || !spotify_here))
        };
        match (&name, wanted) {
            (None, true) => name = claim(&conn).await,
            (Some(held), false) => {
                let _ = conn.release_name(held.as_str()).await;
                log::debug!("media controls: left the widget to the Spotify app");
                name = None;
            }
            _ => {}
        }
    }
    if let Some(held) = name {
        let _ = conn.release_name(held.as_str()).await;
    }
}

/// Take Ember's name on the bus, or a numbered one when another Ember
/// already has it (MPRIS's convention for a second instance).
async fn claim(conn: &Connection) -> Option<String> {
    let numbered = format!("{NAME}.instance{}", std::process::id());
    for name in [NAME.to_owned(), numbered] {
        let flags = fdo::RequestNameFlags::DoNotQueue.into();
        match conn.request_name_with_flags(name.as_str(), flags).await {
            Ok(fdo::RequestNameReply::PrimaryOwner | fdo::RequestNameReply::AlreadyOwner) => {
                log::info!("media controls: on the session bus as {name}");
                return Some(name);
            }
            Ok(_) => continue,
            Err(e) => {
                log::warn!("media controls: can't take {name}: {e}");
                continue;
            }
        }
    }
    None
}

/// Store the new state and tell listeners what changed.
async fn update(iface: &InterfaceRef<Player>, state: State) {
    let emitter = iface.signal_emitter();
    let mut player = iface.get_mut().await;
    let old = player.state.replace(state.clone());
    let changed = |f: fn(&State) -> String| old.as_ref().map(f) != Some(f(&state));
    // A failed signal only means nobody hears it; nothing to do about it.
    if changed(|s| format!("{:?}", s.song)) {
        let _ = player.metadata_changed(emitter).await;
        let _ = player.can_seek_changed(emitter).await;
    }
    if changed(|s| format!("{:?}", s.status)) {
        let _ = player.playback_status_changed(emitter).await;
    }
    if changed(|s| s.volume.to_string()) {
        let _ = player.volume_changed(emitter).await;
    }
    if changed(|s| s.shuffle.to_string()) {
        let _ = player.shuffle_changed(emitter).await;
    }
    if changed(|s| format!("{:?}", s.repeat)) {
        let _ = player.loop_status_changed(emitter).await;
    }
    // Same song, different place than the clock says: a seek.
    let seeked = old.as_ref().is_some_and(|o| {
        o.song.as_ref().map(|s| &s.uri) == state.song.as_ref().map(|s| &s.uri)
            && (i64::from(o.position(state.at)) - i64::from(state.position_ms)).abs()
                > super::SEEK_TOLERANCE.as_millis() as i64
    });
    if seeked {
        let _ = Player::seeked(emitter, micros(state.position(Instant::now()))).await;
    }
}

fn micros(ms: u32) -> i64 {
    i64::from(ms) * 1000
}

/// A D-Bus path for the song, as MPRIS wants one.
fn track_id(uri: &str) -> String {
    let id: String = uri
        .rsplit(':')
        .next()
        .unwrap_or_default()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    if id.is_empty() {
        NO_TRACK.to_owned()
    } else {
        format!("/app/ember/track/{id}")
    }
}

/// `org.mpris.MediaPlayer2`: who Ember is.
struct Root;

#[interface(name = "org.mpris.MediaPlayer2")]
impl Root {
    fn raise(&self) {}
    fn quit(&self) {}
    #[zbus(property)]
    fn can_quit(&self) -> bool {
        false
    }
    #[zbus(property)]
    fn can_raise(&self) -> bool {
        false
    }
    #[zbus(property)]
    fn has_track_list(&self) -> bool {
        false
    }
    #[zbus(property)]
    fn identity(&self) -> &str {
        "Ember"
    }
    #[zbus(property)]
    fn supported_uri_schemes(&self) -> Vec<String> {
        vec!["spotify".into(), "https".into()]
    }
    #[zbus(property)]
    fn supported_mime_types(&self) -> Vec<String> {
        Vec::new()
    }
}

/// `org.mpris.MediaPlayer2.Player`: the song and the buttons.
struct Player {
    state: Option<State>,
    controls: UnboundedSender<Control>,
}

impl Player {
    fn send(&self, control: Control) {
        let _ = self.controls.send(control);
    }

    fn song(&self) -> Option<&super::Song> {
        self.state.as_ref()?.song.as_ref()
    }
}

#[interface(name = "org.mpris.MediaPlayer2.Player")]
impl Player {
    fn next(&self) {
        self.send(Control::Next);
    }
    fn previous(&self) {
        self.send(Control::Previous);
    }
    fn pause(&self) {
        self.send(Control::Pause);
    }
    fn play_pause(&self) {
        self.send(Control::Toggle);
    }
    fn stop(&self) {
        self.send(Control::Stop);
    }
    fn play(&self) {
        self.send(Control::Play);
    }
    fn seek(&self, offset: i64) {
        self.send(Control::SeekBy(offset / 1000));
    }
    fn set_position(&self, track_id: ObjectPath<'_>, position: i64) {
        let Some(song) = self.song() else { return };
        // The spec: ignore a stale track or a place past the end.
        if track_id.as_str() != self::track_id(&song.uri)
            || position < 0
            || position > micros(song.duration_ms)
        {
            return;
        }
        self.send(Control::SetPosition((position / 1000) as u32));
    }
    fn open_uri(&self, uri: String) {
        self.send(Control::OpenUri(uri));
    }

    #[zbus(signal)]
    async fn seeked(emitter: &SignalEmitter<'_>, position: i64) -> zbus::Result<()>;

    #[zbus(property)]
    fn playback_status(&self) -> &str {
        match self.state.as_ref().map(|s| s.status) {
            Some(Status::Playing) => "Playing",
            Some(Status::Paused) => "Paused",
            _ => "Stopped",
        }
    }
    #[zbus(property)]
    fn loop_status(&self) -> &str {
        match self.state.as_ref().map(|s| s.repeat) {
            Some(Repeat::Context) => "Playlist",
            Some(Repeat::Track) => "Track",
            _ => "None",
        }
    }
    #[zbus(property)]
    fn set_loop_status(&mut self, value: String) {
        let mode = match value.as_str() {
            "Playlist" => Repeat::Context,
            "Track" => Repeat::Track,
            _ => Repeat::Off,
        };
        self.send(Control::SetRepeat(mode));
    }
    #[zbus(property)]
    fn rate(&self) -> f64 {
        1.0
    }
    #[zbus(property)]
    fn set_rate(&mut self, _rate: f64) {}
    #[zbus(property)]
    fn minimum_rate(&self) -> f64 {
        1.0
    }
    #[zbus(property)]
    fn maximum_rate(&self) -> f64 {
        1.0
    }
    #[zbus(property)]
    fn shuffle(&self) -> bool {
        self.state.as_ref().is_some_and(|s| s.shuffle)
    }
    #[zbus(property)]
    fn set_shuffle(&mut self, on: bool) {
        self.send(Control::SetShuffle(on));
    }
    #[zbus(property)]
    fn metadata(&self) -> HashMap<String, Value<'_>> {
        let mut map = HashMap::new();
        let Some(song) = self.song() else {
            let none = ObjectPath::try_from(NO_TRACK).expect("valid path");
            map.insert("mpris:trackid".into(), Value::new(none));
            return map;
        };
        if let Ok(path) = ObjectPath::try_from(track_id(&song.uri)) {
            map.insert("mpris:trackid".into(), Value::new(path));
        }
        map.insert("mpris:length".into(), Value::new(micros(song.duration_ms)));
        map.insert("xesam:title".into(), Value::new(song.title.clone()));
        map.insert("xesam:artist".into(), Value::new(song.artists.clone()));
        if let Some(album) = &song.album {
            map.insert("xesam:album".into(), Value::new(album.clone()));
        }
        if let Some(url) = &song.art_url {
            map.insert("mpris:artUrl".into(), Value::new(url.clone()));
        }
        if let Some(id) = song.uri.strip_prefix("spotify:track:") {
            map.insert(
                "xesam:url".into(),
                Value::new(format!("https://open.spotify.com/track/{id}")),
            );
        }
        map
    }
    #[zbus(property)]
    fn volume(&self) -> f64 {
        self.state
            .as_ref()
            .map_or(0.0, |s| f64::from(s.volume) / 100.0)
    }
    #[zbus(property)]
    fn set_volume(&mut self, volume: f64) {
        self.send(Control::SetVolume(volume.clamp(0.0, 1.0)));
    }
    /// Asked for when wanted; MPRIS says not to signal it (Seeked does).
    #[zbus(property(emits_changed_signal = "false"))]
    fn position(&self) -> i64 {
        self.state
            .as_ref()
            .map_or(0, |s| micros(s.position(Instant::now())))
    }
    #[zbus(property)]
    fn can_go_next(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_go_previous(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_play(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_pause(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_seek(&self) -> bool {
        self.song().is_some()
    }
    #[zbus(property(emits_changed_signal = "const"))]
    fn can_control(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn track_ids_are_object_paths() {
        let id = track_id("spotify:track:4uLU6hMCjMI75M1A2tKUQC");
        assert_eq!(id, "/app/ember/track/4uLU6hMCjMI75M1A2tKUQC");
        assert!(ObjectPath::try_from(id).is_ok());
        assert_eq!(track_id(""), NO_TRACK);
        assert!(ObjectPath::try_from(track_id("spotify:episode:a-b_c")).is_ok());
    }
}
