//! The Iced application: state, messages and update logic.
//!
//! `update` only ever does cheap, in-memory work and hands everything slow to
//! the engine, so the window stays responsive.

mod state;
mod view;

use std::time::Duration;

use iced::{
    Event as IcedEvent, Subscription, Task, event,
    futures::channel::oneshot,
    keyboard::{self, Key, key::Named},
    widget::image,
    window,
};
use tokio_stream::wrappers::UnboundedReceiverStream;

use crate::{
    config::AppConfig,
    engine::{self, Command, ConnectionState, DeviceInfo, EngineHandle, Event, volume},
    spotify::SpotifyLink,
};

pub use state::{PlayStatus, Playback};

const LOGO_PNG: &[u8] = include_bytes!("../../assets/logo/png/ember-128.png");
const ICON_PNG: &[u8] = include_bytes!("../../assets/logo/png/ember-256.png");
/// Give the engine this long to disconnect cleanly before quitting anyway.
const QUIT_GRACE: Duration = Duration::from_secs(2);

#[derive(Debug, Clone)]
pub enum Message {
    Engine(Event),
    EngineGone,
    SignIn,
    CancelSignIn,
    OpenSignInPage,
    CopySignInLink,
    Retry,
    SignOut,
    PlayPause,
    Next,
    Previous,
    VolumeDragged(f32),
    VolumeReleased,
    LinkChanged(String),
    PlayLink,
    PlayLikedSongs,
    DeviceSelected(DeviceInfo),
    ToggleClientIdForm,
    ClientIdChanged(String),
    SaveClientId,
    UseDefaultClientId,
    DismissNotice,
    CloseRequested,
    Quit,
}

pub struct App {
    engine: EngineHandle,
    connection: ConnectionState,
    playback: Playback,
    link: String,
    link_error: Option<String>,
    notice: Option<String>,
    closing: bool,
    logo: image::Handle,
    custom_client_id: bool,
    devices: Vec<DeviceInfo>,
    client_id_form: bool,
    client_id_input: String,
}

impl App {
    fn new(config: AppConfig) -> (Self, Task<Message>) {
        let custom_client_id = config.uses_custom_client_id();
        let (engine, events) = engine::spawn(config);
        let app = Self {
            engine,
            connection: ConnectionState::Starting,
            playback: Playback::default(),
            link: String::new(),
            link_error: None,
            notice: None,
            closing: false,
            // Created once: a handle made inside `view` would be decoded every frame.
            logo: image::Handle::from_bytes(LOGO_PNG),
            custom_client_id,
            devices: Vec::new(),
            client_id_form: false,
            client_id_input: String::new(),
        };
        let events = Task::run(UnboundedReceiverStream::new(events), Message::Engine)
            .chain(Task::done(Message::EngineGone));
        (app, events)
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Engine(event) => return self.on_engine_event(event),
            Message::EngineGone => {
                if self.closing {
                    return iced::exit();
                }
                self.connection = ConnectionState::Failed {
                    message: "Ember's playback engine stopped. Please restart Ember.".into(),
                };
            }
            Message::SignIn => {
                self.notice = None;
                self.engine.send(Command::SignIn);
            }
            Message::CancelSignIn => self.engine.send(Command::CancelSignIn),
            Message::OpenSignInPage => {
                if let ConnectionState::WaitingForBrowser { url, .. } = &self.connection {
                    let url = url.clone();
                    // Spawning the browser can take a moment; keep it off the UI thread.
                    std::thread::spawn(move || {
                        if let Err(e) = open::that_detached(&url) {
                            log::warn!("could not open browser: {e}");
                        }
                    });
                }
            }
            Message::CopySignInLink => {
                if let ConnectionState::WaitingForBrowser { url, .. } = &self.connection {
                    self.notice = Some("Sign-in link copied. Paste it into your browser.".into());
                    return iced::clipboard::write(url.clone());
                }
            }
            Message::Retry => self.engine.send(Command::Retry),
            Message::SignOut => self.engine.send(Command::SignOut),
            Message::PlayPause => {
                if self.is_connected() {
                    self.playback.toggle_optimistic();
                    self.engine.send(Command::PlayPause);
                }
            }
            Message::Next => self.send_if_connected(Command::Next),
            Message::Previous => self.send_if_connected(Command::Previous),
            Message::VolumeDragged(percent) => {
                let v = volume::from_percent(percent);
                self.playback.drag_volume(v);
                self.send_if_connected(Command::SetVolume(v));
            }
            Message::VolumeReleased => self.playback.release_volume(),
            Message::LinkChanged(link) => {
                self.link = link;
                self.link_error = None;
            }
            Message::PlayLink => match SpotifyLink::parse(&self.link) {
                Ok(link) => {
                    self.link.clear();
                    self.link_error = None;
                    self.playback.status = PlayStatus::Loading;
                    self.send_if_connected(Command::PlayLink(link));
                }
                Err(e) => self.link_error = Some(e.to_string()),
            },
            Message::PlayLikedSongs => {
                self.playback.status = PlayStatus::Loading;
                self.send_if_connected(Command::PlayLikedSongs);
            }
            Message::DeviceSelected(device) => {
                if !device.is_active {
                    self.send_if_connected(Command::TransferTo(device.id));
                }
            }
            Message::ToggleClientIdForm => self.client_id_form = !self.client_id_form,
            Message::ClientIdChanged(id) => self.client_id_input = id,
            Message::SaveClientId => {
                self.engine
                    .send(Command::SetClientId(self.client_id_input.trim().to_owned()));
                self.client_id_form = false;
            }
            Message::UseDefaultClientId => {
                self.engine.send(Command::SetClientId(String::new()));
                self.client_id_input.clear();
                self.client_id_form = false;
            }
            Message::DismissNotice => self.notice = None,
            Message::CloseRequested => {
                if self.closing {
                    return iced::exit();
                }
                self.closing = true;
                self.engine.send(Command::Shutdown);
                return Task::perform(delay(QUIT_GRACE), |_| Message::Quit);
            }
            Message::Quit => return iced::exit(),
        }
        Task::none()
    }

    fn on_engine_event(&mut self, event: Event) -> Task<Message> {
        match event {
            Event::Connection(state) => {
                if !matches!(state, ConnectionState::Connected { .. }) {
                    self.playback = Playback {
                        volume: self.playback.volume,
                        ..Playback::default()
                    };
                }
                self.connection = state;
            }
            Event::Playback(update) => self.playback.apply(update),
            Event::Devices(devices) => self.devices = devices,
            Event::ClientId { custom } => self.custom_client_id = custom,
            Event::Notice(text) => self.notice = Some(text),
            Event::Stopped => {
                if self.closing {
                    return iced::exit();
                }
            }
        }
        Task::none()
    }

    fn subscription(&self) -> Subscription<Message> {
        Subscription::batch([
            window::close_requests().map(|_| Message::CloseRequested),
            event::listen_with(shortcut),
        ])
    }

    fn is_connected(&self) -> bool {
        matches!(self.connection, ConnectionState::Connected { .. })
    }

    fn send_if_connected(&self, command: Command) {
        if self.is_connected() {
            self.engine.send(command);
        }
    }
}

/// Keyboard shortcuts. Ignored while a text field has focus.
fn shortcut(event: IcedEvent, status: event::Status, _window: window::Id) -> Option<Message> {
    if status == event::Status::Captured {
        return None;
    }
    let IcedEvent::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) = event else {
        return None;
    };
    match key.as_ref() {
        Key::Named(Named::Space | Named::MediaPlayPause) => Some(Message::PlayPause),
        Key::Named(Named::MediaTrackNext) => Some(Message::Next),
        Key::Named(Named::MediaTrackPrevious) => Some(Message::Previous),
        Key::Named(Named::ArrowRight) if modifiers.command() => Some(Message::Next),
        Key::Named(Named::ArrowLeft) if modifiers.command() => Some(Message::Previous),
        _ => None,
    }
}

/// A timer that doesn't need a specific async runtime and doesn't block one.
async fn delay(duration: Duration) {
    let (tx, rx) = oneshot::channel();
    std::thread::spawn(move || {
        std::thread::sleep(duration);
        let _ = tx.send(());
    });
    let _ = rx.await;
}

/// Open the Ember window. Returns when the window closes.
pub fn run(config: AppConfig) -> iced::Result {
    let icon = window::icon::from_file_data(ICON_PNG, None)
        .inspect_err(|e| log::warn!("window icon unavailable: {e}"))
        .ok();

    iced::application(move || App::new(config.clone()), App::update, App::view)
        .title("Ember")
        .theme(iced::Theme::Dark)
        .subscription(App::subscription)
        .window(window::Settings {
            size: iced::Size::new(720.0, 520.0),
            min_size: Some(iced::Size::new(420.0, 420.0)),
            icon,
            exit_on_close_request: false,
            ..window::Settings::default()
        })
        .centered()
        .run()
}
