use std::ffi::OsStr;
use std::fs::File;
use std::io;
use std::ops::Div;
use std::path::PathBuf;
use std::thread::Thread;
use std::time::{Duration, Instant};

use iced::Length::Fill;
use iced::border::Radius;
use iced::keyboard::Key;
use iced::keyboard::key::Named;
use iced::widget::button::Style;
use iced::widget::slider::{Handle, HandleShape, Rail};
use iced::widget::{
    ProgressBar, Slider, Space, button, column, container, progress_bar, row, slider, text,
};
use iced::{Background, Border, Color, Element, Padding, Shadow, Task, Theme, executor, keyboard};
use iced::{Length, window};
use iced::{Size, Subscription};
use rodio::{Decoder, MixerDeviceSink, Source};

#[derive(Debug, Clone)]
enum Message {
    MusicDropped(Result<PathBuf, Error>),
    PickingMusic,
    UpdateProgressBar(Instant),
    Seeking(f32),
    Keystroke(keyboard::Event),
}

#[derive(Debug, Clone)]
pub enum Error {
    DialogClosed,
    IoError(io::ErrorKind),
}

#[derive(Default)]
struct WindowSize {
    height: f32,
    width: f32,
}

#[derive(Default)]
enum AppState {
    MusicPlaying,
    #[default]
    Idle,
}

struct App {
    window_size: WindowSize,
    app_state: AppState,
    current_music: Option<PathBuf>,
    audio_player: rodio::Player,
    audio_handle: MixerDeviceSink,
    music_progress: f32,
    music_total_duration: Duration,
    music_paused: bool,
}

impl App {
    fn init() -> (Self, Task<Message>) {
        let handle =
            rodio::DeviceSinkBuilder::open_default_sink().expect("open default audio stream");
        (
            App {
                window_size: WindowSize {
                    height: 1080.0,
                    width: 830.0,
                },
                app_state: AppState::Idle,
                current_music: None,
                audio_player: rodio::Player::connect_new(&handle.mixer()),
                audio_handle: handle,
                music_progress: 0.0,
                music_total_duration: Duration::new(0, 0),
                music_paused: false,
            },
            Task::none(),
        )
    }
    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::MusicDropped(result) => {
                self.handle_music_drop(result);
                Task::none()
            }
            Message::PickingMusic => Task::perform(pick_music(), Message::MusicDropped),
            Message::UpdateProgressBar(_instant) => {
                self.update_progress_bar();
                Task::none()
            }
            Message::Seeking(new_value) => {
                let seek_position =
                    ((new_value - 0.0) / 100.0) * self.music_total_duration.as_secs_f32();
                let d = Duration::from_secs_f32(seek_position);
                let _ = self.audio_player.try_seek(d);
                self.music_progress = new_value;
                Task::none()
            }
            Message::Keystroke(e) => match e {
                keyboard::Event::KeyPressed {
                    key,
                    modified_key,
                    physical_key,
                    location,
                    modifiers,
                    text,
                    repeat,
                } => {
                    match key.as_ref() {
                        Key::Named(Named::ArrowRight) => {
                            _ = self.audio_player.try_seek(
                                self.audio_player
                                    .get_pos()
                                    .saturating_add(Duration::new(2, 0)),
                            );
                        }
                        Key::Named(Named::ArrowLeft) => {
                            _ = self.audio_player.try_seek(
                                self.audio_player
                                    .get_pos()
                                    .saturating_sub(Duration::new(2, 0)),
                            );
                        }
                        Key::Named(Named::Space) => {
                            if self.music_paused {
                                self.audio_player.play();
                                self.music_paused = !self.music_paused;
                            } else {
                                self.audio_player.pause();
                                self.music_paused = true;
                            }
                        }
                        _ => {}
                    }
                    Task::none()
                }
                _ => Task::none(),
            },
        }
    }

    fn update_progress_bar(&mut self) {
        let time_left =
            self.music_total_duration.as_secs_f32() - self.audio_player.get_pos().as_secs_f32();
        let time_passed = self.music_total_duration.as_secs_f32() - time_left;
        let source_span = time_passed / self.music_total_duration.as_secs_f32();
        let traget_span = source_span * 100.0;
        self.music_progress = traget_span;
    }

    fn handle_music_drop(&mut self, result: Result<PathBuf, Error>) {
        if let Ok(path) = result {
            let ext = path.extension().and_then(OsStr::to_str).unwrap();
            if ext == "mp3" || ext == "wav" || ext == "flac" {
                self.current_music = Some(path)
            } else {
                println!("What kind of file is this");
            }
        }
        self.play_music();
        self.app_state = AppState::MusicPlaying;
    }
    fn view(&self) -> Element<'_, Message> {
        let waiting_text = text("Waiting for file");
        let playing_text = text("Playing your awesome music!!!");
        let b = button(text("Pick Music").center().size(20))
            .on_press(Message::PickingMusic)
            .style(|_, _| Style {
                background: Some(Background::Color(
                    Theme::CatppuccinMocha
                        .extended_palette()
                        .background
                        .strong
                        .color,
                )),
                text_color: Theme::CatppuccinMocha
                    .extended_palette()
                    .success
                    .strong
                    .color,
                border: Border {
                    color: Theme::CatppuccinMocha.palette().success,
                    width: 5.0,
                    radius: Radius {
                        top_left: 20.0,
                        top_right: 20.0,
                        bottom_right: 20.0,
                        bottom_left: 20.0,
                    },
                },
                shadow: Shadow::default(),
                snap: true,
            })
            .width(180)
            .height(80);
        let pb = self.progress_bar();
        let mut layout = column![];
        match self.app_state {
            AppState::Idle => {
                layout = column![waiting_text.center(), Space::new().height(20), b];
            }
            AppState::MusicPlaying => {
                layout = column![
                    playing_text.center(),
                    Space::new().height(20),
                    b,
                    Space::new().height(20),
                ];
            }
        }
        let window = container(layout)
            .center(Length::Fill)
            .padding(10)
            .style(container::rounded_box);

        container(column![window, pb])
            .padding(Padding {
                top: 0.0,
                right: 2.0,
                bottom: 3.0,
                left: 2.0,
            })
            .into()
    }

    fn progress_bar(&self) -> Slider<'_, f32, Message> {
        let pb =
            slider(0.0..=100.0, self.music_progress, Message::Seeking).style(|_theme, _status| {
                iced::widget::slider::Style {
                    rail: Rail {
                        backgrounds: (
                            Background::Color(Theme::CatppuccinMocha.palette().primary),
                            Background::Color(Theme::CatppuccinMocha.palette().background),
                        ),
                        width: 30.0,
                        border: iced::Border::default(),
                    },
                    handle: Handle {
                        shape: HandleShape::Rectangle {
                            width: 0,
                            border_radius: Radius::default(),
                        },
                        background: Background::Color(Theme::CatppuccinMocha.palette().success),
                        border_width: 0.0,
                        border_color: Color::default(),
                    },
                }
            });
        pb
    }
    fn subscription_to_update_progress_bar(&self) -> Subscription<Message> {
        Subscription::batch(vec![
            match self.app_state {
                AppState::MusicPlaying => {
                    iced::time::every(Duration::new(0, 50)).map(Message::UpdateProgressBar)
                }
                AppState::Idle => Subscription::none(),
            },
            keyboard::listen().map(Message::Keystroke),
        ])
    }

    fn play_music(&mut self) {
        self.audio_player.clear();
        let music_file = File::open(self.current_music.clone().unwrap()).unwrap();
        let source = Decoder::try_from(music_file).unwrap();
        self.music_total_duration = source.total_duration().unwrap_or(Duration::new(0, 0));
        self.audio_player.append(source);
        self.audio_player.play();
    }
}

pub fn main() -> iced::Result {
    let window_width = 830.0;
    let window_height = 1080.0;
    iced::application(App::init, App::update, App::view)
        .window_size(iced::Size::new(window_width, window_height))
        .subscription(App::subscription_to_update_progress_bar)
        .theme(iced::Theme::CatppuccinMocha)
        .run()
}

async fn pick_music() -> Result<PathBuf, Error> {
    let handle = rfd::FileDialog::new()
        .set_title("Choose a file name...")
        .pick_file()
        .ok_or(Error::DialogClosed)?;
    Ok(handle)
}
