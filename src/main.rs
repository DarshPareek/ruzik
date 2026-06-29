use std::ffi::OsStr;
use std::fs::File;
use std::io;
use std::path::PathBuf;

use iced::widget::{Space, button, column, container, row, text};
use iced::{Element, Task};
use iced::{Length, window};
use iced::{Size, Subscription};
use rodio::{Decoder, MixerDeviceSink};

#[derive(Debug, Clone)]
enum Message {
    MusicDropped(Result<PathBuf, Error>),
    PickingMusic,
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
            },
            Task::none(),
        )
    }
    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::MusicDropped(result) => {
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
                Task::none()
            }
            Message::PickingMusic => Task::perform(pick_music(), Message::MusicDropped),
        }
    }
    fn view(&self) -> Element<'_, Message> {
        let waiting_text = text("Waiting for file");
        let playing_text = text("Playing your awesome music!!!");
        let b = row![
            Space::new().width(7),
            button("Pick Music").on_press(Message::PickingMusic)
        ];
        let mut layout = column![];
        match self.app_state {
            AppState::Idle => {
                layout = column![waiting_text, Space::new().height(20), b];
            }
            AppState::MusicPlaying => {
                layout = column![playing_text, Space::new().height(20), b];
            }
        }
        container(layout)
            .center(Length::Fill)
            .padding(10)
            .style(container::rounded_box)
            .into()
    }
    fn play_music(&self) {
        self.audio_player.clear();
        let music_file = File::open(self.current_music.clone().unwrap()).unwrap();
        let source = Decoder::try_from(music_file).unwrap();
        self.audio_player.append(source);
        self.audio_player.play();
    }
}

pub fn main() -> iced::Result {
    let window_width = 830.0;
    let window_height = 1080.0;
    iced::application(App::init, App::update, App::view)
        .window_size(iced::Size::new(window_width, window_height))
        .run()
}

async fn pick_music() -> Result<PathBuf, Error> {
    let handle = rfd::FileDialog::new()
        .set_title("Choose a file name...")
        .pick_file()
        .ok_or(Error::DialogClosed)?;
    Ok(handle)
}
