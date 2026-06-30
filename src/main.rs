use std::ffi::OsStr;
use std::fs::File;
use std::io;
use std::ops::Div;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use iced::border::Radius;
use iced::widget::slider::{Handle, HandleShape, Rail};
use iced::widget::{
    ProgressBar, Slider, Space, button, column, container, progress_bar, row, slider, text,
};
use iced::{Background, Border, Color, Element, Task, executor};
use iced::{Length, window};
use iced::{Size, Subscription};
use rodio::{Decoder, MixerDeviceSink, Source};

#[derive(Debug, Clone)]
enum Message {
    MusicDropped(Result<PathBuf, Error>),
    PickingMusic,
    UpdateProgressBar(Instant),
    Seeking(f32),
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
                let res = self.audio_player.try_seek(d);
                println!("{}", d.as_secs_f32());
                match res {
                    Ok(a) => {
                        println!("SEEK SUCCESS");
                    }
                    Err(_) => {
                        println!("SEEK Fail");
                    }
                }
                self.music_progress = new_value;
                Task::none()
            }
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
        let b = row![
            Space::new().width(7),
            button("Pick Music").on_press(Message::PickingMusic)
        ];
        // let pb = progress_bar(0.0..=100.0, self.music_progress);
        let pb =
            slider(0.0..=100.0, self.music_progress, Message::Seeking).style(|_theme, _status| {
                iced::widget::slider::Style {
                    rail: Rail {
                        backgrounds: (
                            Background::Color(Color::from_rgb8(130, 30, 140)),
                            Background::Color(Color::from_rgb8(20, 20, 30)),
                        ),
                        width: 30.0,
                        border: iced::Border::default(),
                    },
                    handle: Handle {
                        shape: HandleShape::Rectangle {
                            width: 0,
                            border_radius: Radius::default(),
                        },
                        background: Background::Color(Color {
                            r: 200.0,
                            g: 200.0,
                            b: 50.0,
                            a: 1.0,
                        }),
                        border_width: 0.0,
                        border_color: Color {
                            r: 200.0,
                            g: 200.0,
                            b: 50.0,
                            a: 1.0,
                        },
                    },
                }
            });
        let mut layout = column![];
        match self.app_state {
            AppState::Idle => {
                layout = column![waiting_text, Space::new().height(20), b];
            }
            AppState::MusicPlaying => {
                layout = column![
                    playing_text,
                    Space::new().height(20),
                    b,
                    Space::new().height(20),
                    pb
                ];
            }
        }
        container(layout)
            .center(Length::Fill)
            .padding(10)
            .style(container::rounded_box)
            .into()
    }
    pub fn subscription(&self) -> Subscription<Message> {
        match self.app_state {
            AppState::MusicPlaying => {
                iced::time::every(Duration::new(0, 50)).map(Message::UpdateProgressBar)
            }
            AppState::Idle => Subscription::none(),
        }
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
        .subscription(App::subscription)
        .run()
}

async fn pick_music() -> Result<PathBuf, Error> {
    let handle = rfd::FileDialog::new()
        .set_title("Choose a file name...")
        .pick_file()
        .ok_or(Error::DialogClosed)?;
    Ok(handle)
}
