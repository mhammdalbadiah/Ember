//! Phase 1 layout: deliberately plain. Styling and themes come in later phases.

use iced::{
    Alignment, Element, Length,
    widget::{
        button, center, column, container, image, pick_list, row, rule, slider, space, text,
        text_input,
    },
};

use super::{App, Message, PlayStatus};
use crate::engine::{ConnectionState, volume};

impl App {
    pub(super) fn view(&self) -> Element<'_, Message> {
        let body: Element<'_, Message> = match &self.connection {
            ConnectionState::Starting => status_screen(self, "Starting Ember…", None),
            ConnectionState::Connecting => status_screen(self, "Connecting to Spotify…", None),
            ConnectionState::SignedOut { message } => self.sign_in_view(message.as_deref()),
            ConnectionState::WaitingForBrowser { browser_opened, .. } => {
                self.waiting_view(*browser_opened)
            }
            ConnectionState::Reconnecting {
                message,
                retry_in_secs,
            } => status_screen(
                self,
                message,
                Some(
                    column![
                        text(format!("Trying again in {retry_in_secs} s…")).size(14),
                        button("Retry now").on_press(Message::Retry),
                    ]
                    .spacing(12)
                    .align_x(Alignment::Center)
                    .into(),
                ),
            ),
            ConnectionState::Failed { message } => status_screen(
                self,
                message,
                Some(
                    row![
                        button("Retry").on_press(Message::Retry),
                        button("Sign out")
                            .style(button::secondary)
                            .on_press(Message::SignOut),
                    ]
                    .spacing(12)
                    .into(),
                ),
            ),
            ConnectionState::Connected { username } => self.player_view(username),
        };

        let mut layout = column![body].spacing(12).padding(24).height(Length::Fill);
        if let Some(notice) = &self.notice {
            layout = layout.push(
                container(
                    row![
                        text(notice).size(14).width(Length::Fill),
                        button("Dismiss")
                            .style(button::text)
                            .on_press(Message::DismissNotice),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(8),
                )
                .padding(12)
                .style(container::rounded_box),
            );
        }
        layout.into()
    }

    fn sign_in_view(&self, message: Option<&str>) -> Element<'_, Message> {
        let mut content = column![
            self.logo(),
            text("Ember").size(32),
            text("Sign in with your Spotify Premium account to start listening.").size(15),
            button(text("Sign in with Spotify").size(16))
                .padding([10, 24])
                .on_press(Message::SignIn),
        ]
        .spacing(16)
        .align_x(Alignment::Center);

        if let Some(message) = message {
            content = content.push(text(message.to_owned()).size(14).style(text::danger));
        }
        content = content.push(self.client_id_section());
        center(content).into()
    }

    fn client_id_section(&self) -> Element<'_, Message> {
        let status = if self.custom_client_id {
            "Using your own Spotify client ID."
        } else {
            "Using Ember's shared client ID."
        };
        let toggle = button(
            text(if self.client_id_form {
                "Hide"
            } else {
                "Use my own client ID"
            })
            .size(13),
        )
        .style(button::text)
        .on_press(Message::ToggleClientIdForm);
        let mut section = column![
            row![text(status).size(12), toggle]
                .spacing(8)
                .align_y(Alignment::Center)
        ]
        .spacing(8)
        .align_x(Alignment::Center)
        .max_width(460);
        if self.client_id_form {
            section = section.push(
                text(
                    "Recommended: Spotify limits how often the shared ID can be used. Create a \
                     free app at developer.spotify.com/dashboard with the redirect URI \
                     http://127.0.0.1:5588/login, then paste its Client ID here.",
                )
                .size(12),
            );
            section = section.push(
                row![
                    text_input("32-character Client ID", &self.client_id_input)
                        .on_input(Message::ClientIdChanged)
                        .on_submit(Message::SaveClientId)
                        .padding(6),
                    button("Save").on_press(Message::SaveClientId),
                    button("Use default")
                        .style(button::secondary)
                        .on_press(Message::UseDefaultClientId),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            );
        }
        section.into()
    }

    fn waiting_view(&self, browser_opened: bool) -> Element<'_, Message> {
        let headline = if browser_opened {
            "Finish signing in in your browser."
        } else {
            "Ember couldn't open your browser."
        };
        let content = column![
            self.logo(),
            text(headline).size(20),
            text("Approve Ember on the Spotify page, then come back here.").size(14),
            row![
                button("Open sign-in page").on_press(Message::OpenSignInPage),
                button("Copy link")
                    .style(button::secondary)
                    .on_press(Message::CopySignInLink),
                button("Cancel")
                    .style(button::text)
                    .on_press(Message::CancelSignIn),
            ]
            .spacing(12),
        ]
        .spacing(16)
        .align_x(Alignment::Center);
        center(content).into()
    }

    fn player_view(&self, username: &str) -> Element<'_, Message> {
        let p = &self.playback;
        let connected = true;

        let now_playing: Element<'_, Message> = match &p.track {
            Some(track) => column![
                text(&track.title).size(26),
                text(track.artist_line()).size(16),
                text(track.album.clone().unwrap_or_default()).size(13),
            ]
            .spacing(6)
            .align_x(Alignment::Center)
            .into(),
            None if p.status == PlayStatus::Loading => text("Loading…").size(20).into(),
            None => column![
                text("Nothing playing").size(22),
                text(
                    "Press Play to start your Liked Songs, paste a link below, \
                      or pick \"Ember\" as the device in any Spotify app."
                )
                .size(14),
            ]
            .spacing(6)
            .align_x(Alignment::Center)
            .into(),
        };

        let play_label = match p.status {
            PlayStatus::Playing => "Pause",
            PlayStatus::Loading => "Loading…",
            PlayStatus::Paused | PlayStatus::Idle => "Play",
        };
        let controls = row![
            button("Previous").on_press_maybe(connected.then_some(Message::Previous)),
            button(text(play_label).size(18))
                .padding([10, 28])
                .on_press(Message::PlayPause),
            button("Next").on_press_maybe(connected.then_some(Message::Next)),
        ]
        .spacing(16)
        .align_y(Alignment::Center);

        let percent = volume::to_percent(p.volume);
        let volume_row = row![
            text("Volume").size(14),
            slider(0.0..=100.0, f32::from(percent), Message::VolumeDragged)
                .on_release(Message::VolumeReleased)
                .width(Length::Fixed(220.0)),
            text(format!("{percent}%"))
                .size(14)
                .width(Length::Fixed(44.0)),
        ]
        .spacing(12)
        .align_y(Alignment::Center);

        let mut link_box = column![
            row![
                text_input(
                    "Paste a Spotify link to a song, album or playlist",
                    &self.link
                )
                .on_input(Message::LinkChanged)
                .on_submit(Message::PlayLink)
                .padding(8),
                button("Play link").on_press(Message::PlayLink),
                button("Liked Songs")
                    .style(button::secondary)
                    .on_press(Message::PlayLikedSongs),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        ]
        .spacing(6);
        if let Some(error) = &self.link_error {
            link_box = link_box.push(text(error.clone()).size(13).style(text::danger));
        }

        let active = self.devices.iter().find(|d| d.is_active).cloned();
        let device_row: Element<'_, Message> = if self.devices.is_empty() {
            text("No Spotify app found yet. Press Play and Ember will open it.")
                .size(13)
                .into()
        } else {
            row![
                text(if active.is_some() {
                    "Playing on"
                } else {
                    "Play on"
                })
                .size(13),
                pick_list(self.devices.clone(), active, Message::DeviceSelected)
                    .placeholder("Choose a device")
                    .text_size(13),
            ]
            .spacing(8)
            .align_y(Alignment::Center)
            .into()
        };

        let footer = row![
            text(format!("Signed in as {username}")).size(13),
            space().width(Length::Fill),
            button("Sign out")
                .style(button::text)
                .on_press(Message::SignOut),
        ]
        .align_y(Alignment::Center);

        column![
            center(
                column![now_playing, controls, volume_row]
                    .spacing(28)
                    .align_x(Alignment::Center)
            ),
            link_box,
            device_row,
            rule::horizontal(1),
            footer,
        ]
        .spacing(16)
        .into()
    }

    fn logo(&self) -> Element<'_, Message> {
        image(self.logo.clone())
            .width(Length::Fixed(96.0))
            .height(Length::Fixed(96.0))
            .filter_method(image::FilterMethod::Nearest)
            .into()
    }
}

fn status_screen<'a>(
    app: &'a App,
    message: &str,
    actions: Option<Element<'a, Message>>,
) -> Element<'a, Message> {
    let mut content = column![app.logo(), text(message.to_owned()).size(18)]
        .spacing(16)
        .align_x(Alignment::Center);
    if let Some(actions) = actions {
        content = content.push(actions);
    }
    center(content).into()
}
