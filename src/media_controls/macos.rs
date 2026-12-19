//! Now Playing on macOS: the song in Control Center and on the lock screen,
//! and the media keys (F7 to F9, AirPods, the Touch Bar).
//!
//! macOS delivers those presses through the app's event loop, which a
//! terminal program doesn't have. So while the player runs on its own
//! thread, the main thread becomes a quiet, invisible app (no Dock icon,
//! no menu bar) that runs the event loop and hands the presses over.

// objc's message macros test a `cargo-clippy` feature this crate doesn't have.
#![allow(unexpected_cfgs)]

use std::time::{Duration, Instant};

use objc::{
    class, msg_send,
    runtime::{BOOL, Object},
    sel, sel_impl,
};
use souvlaki::{
    MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig,
    SeekDirection,
};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

use super::{Control, State, Status};

/// How long one turn of the event loop may wait for an event.
const TURN: f64 = 0.05;
/// What a seek key without a length moves by.
const SEEK_STEP_MS: i64 = 10_000;

#[allow(non_upper_case_globals)]
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFRunLoopDefaultMode: *const std::ffi::c_void;
    fn CFRunLoopRunInMode(
        mode: *const std::ffi::c_void,
        seconds: f64,
        return_after_source_handled: u8,
    ) -> i32;
}

// NSApplication lives in AppKit.
#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {}

/// `kCFRunLoopRunFinished`: the loop had nothing to wait on.
const RUN_FINISHED: i32 = 1;
/// `NSApplicationActivationPolicyProhibited`: no Dock icon, no menu bar.
const POLICY_PROHIBITED: isize = 2;

pub fn run(
    mut states: UnboundedReceiver<State>,
    controls: UnboundedSender<Control>,
    done: impl Fn() -> bool,
) {
    // Without an app object macOS sends the media keys to Music instead.
    unsafe {
        let app: *mut Object = msg_send![class!(NSApplication), sharedApplication];
        if !app.is_null() {
            let _: BOOL = msg_send![app, setActivationPolicy: POLICY_PROHIBITED];
        }
    }
    let mut media = match MediaControls::new(PlatformConfig {
        display_name: "Ember",
        dbus_name: "ember",
        hwnd: None,
    }) {
        Ok(media) => Some(media),
        Err(e) => {
            log::warn!("media controls off: {e}");
            None
        }
    };
    if let Some(media) = media.as_mut() {
        let tx = controls.clone();
        if let Err(e) = media.attach(move |event| {
            if let Some(control) = control_for(event) {
                let _ = tx.send(control);
            }
        }) {
            log::warn!("media keys off: {e}");
        }
    }

    let mut shown: Option<State> = None;
    while !done() {
        while let Ok(state) = states.try_recv() {
            if let Some(media) = media.as_mut() {
                apply(media, shown.as_ref(), &state);
            }
            shown = Some(state);
        }
        let result = unsafe { CFRunLoopRunInMode(kCFRunLoopDefaultMode, TURN, 0) };
        if result == RUN_FINISHED {
            // Nothing to wait on yet: don't spin.
            std::thread::sleep(Duration::from_secs_f64(TURN));
        }
    }
    if let Some(media) = media.as_mut() {
        let _ = media.set_playback(MediaPlayback::Stopped);
        let _ = media.detach();
    }
}

/// Show `state`, changing only what differs from `shown`.
fn apply(media: &mut MediaControls, shown: Option<&State>, state: &State) {
    if shown.map(|s| &s.song) != Some(&state.song) {
        let artists = state
            .song
            .as_ref()
            .map(|s| s.artists.join(", "))
            .unwrap_or_default();
        let metadata = match &state.song {
            Some(song) => MediaMetadata {
                title: Some(&song.title),
                album: song.album.as_deref(),
                artist: Some(&artists),
                cover_url: song.art_url.as_deref(),
                duration: Some(Duration::from_millis(u64::from(song.duration_ms))),
            },
            None => MediaMetadata::default(),
        };
        let _ = media.set_metadata(metadata);
    }
    let progress = Some(MediaPosition(Duration::from_millis(u64::from(
        state.position(Instant::now()),
    ))));
    let playback = match (state.status, &state.song) {
        (_, None) | (Status::Stopped, _) => MediaPlayback::Stopped,
        (Status::Playing, _) => MediaPlayback::Playing { progress },
        (Status::Paused, _) => MediaPlayback::Paused { progress },
    };
    let _ = media.set_playback(playback);
    if shown.map(|s| s.shuffle) != Some(state.shuffle) {
        let _ = media.set_shuffle(Some(state.shuffle));
    }
}

fn control_for(event: MediaControlEvent) -> Option<Control> {
    let ms = |d: Duration| d.as_millis().min(i64::MAX as u128) as i64;
    Some(match event {
        MediaControlEvent::Play => Control::Play,
        MediaControlEvent::Pause => Control::Pause,
        MediaControlEvent::Toggle => Control::Toggle,
        MediaControlEvent::Next => Control::Next,
        MediaControlEvent::Previous => Control::Previous,
        MediaControlEvent::Stop => Control::Stop,
        MediaControlEvent::Seek(SeekDirection::Forward) => Control::SeekBy(SEEK_STEP_MS),
        MediaControlEvent::Seek(SeekDirection::Backward) => Control::SeekBy(-SEEK_STEP_MS),
        MediaControlEvent::SeekBy(SeekDirection::Forward, d) => Control::SeekBy(ms(d)),
        MediaControlEvent::SeekBy(SeekDirection::Backward, d) => Control::SeekBy(-ms(d)),
        MediaControlEvent::SetPosition(MediaPosition(d)) => {
            Control::SetPosition(ms(d).min(i64::from(u32::MAX)) as u32)
        }
        MediaControlEvent::SetVolume(v) => Control::SetVolume(v.clamp(0.0, 1.0)),
        MediaControlEvent::SetShuffle(on) => Control::SetShuffle(on),
        MediaControlEvent::OpenUri(uri) => Control::OpenUri(uri),
        _ => return None,
    })
}
