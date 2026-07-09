use std::ffi::OsStr;
use std::fs::File;
use std::io;
use std::num::NonZero;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
mod fft;
mod music;
use iced::Subscription;
use iced::border::Radius;
use iced::gradient::ColorStop;
use iced::keyboard::Key;
use iced::keyboard::key::Named;
use iced::widget::button::Style;
use iced::widget::canvas::gradient::Linear;
use iced::widget::canvas::{Gradient, gradient};
use iced::widget::slider::{Handle, HandleShape, Rail};
use iced::widget::{Slider, Space, button, canvas, column, container, slider, text};
use iced::{
    Background, Border, Color, Element, Padding, Rectangle, Renderer, Shadow, Task, Theme,
    keyboard, mouse,
};
use iced::{Length, Point, Size};
use rodio::{Decoder, MixerDeviceSink, Source};

use crate::fft::{amp, complex_to_f32, f32_to_complex, fft};

#[derive(Debug, Clone)]
enum Message {
    MusicDropped(Result<PathBuf, Error>),
    PickingMusic,
    UpdateProgressBar(Instant),
    Seeking(f32),
    Keystroke(keyboard::Event),
    ExtarctSamples,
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

struct AudioSnooper<I> {
    inner: I,
    shared_samples: Arc<Mutex<Vec<f32>>>,
}
impl<I: Source> Iterator for AudioSnooper<I> {
    type Item = I::Item;

    fn next(&mut self) -> Option<Self::Item> {
        let sample = self.inner.next()?;
        if let Ok(mut buf) = self.shared_samples.lock() {
            buf.push(sample);
            if buf.len() > 4096 {
                let excess = buf.len() - 4096;
                buf.drain(0..excess);
            }
        }
        Some(sample)
    }
}

impl<I: Source> Source for AudioSnooper<I> {
    fn channels(&self) -> NonZero<u16> {
        self.inner.channels()
    }
    fn sample_rate(&self) -> NonZero<u32> {
        self.inner.sample_rate()
    }
    fn total_duration(&self) -> Option<std::time::Duration> {
        self.inner.total_duration()
    }
    fn current_span_len(&self) -> Option<usize> {
        self.inner.current_span_len()
    }
    fn try_seek(&mut self, pos: Duration) -> Result<(), rodio::source::SeekError> {
        let result = self.inner.try_seek(pos);
        if result.is_ok() {
            if let Ok(mut buf) = self.shared_samples.lock() {
                buf.clear();
            }
        }
        result
    }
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
    shared_samples: Arc<Mutex<Vec<f32>>>,
    current_samples: Vec<f32>,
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
                shared_samples: Arc::new(Mutex::new(Vec::<f32>::new())),
                current_samples: Vec::<f32>::new(),
            },
            Task::none(),
        )
    }
    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::MusicDropped(result) => self.handle_drop(result),
            Message::PickingMusic => Task::perform(pick_music(), Message::MusicDropped),
            Message::UpdateProgressBar(_instant) => self.update_progress_bar(),
            Message::Seeking(new_value) => self.handle_seek(new_value),
            Message::Keystroke(e) => self.handle_keyboard(e),
            Message::ExtarctSamples => Task::none(),
        }
    }

    fn update_progress_bar(&mut self) -> Task<Message> {
        let this = &mut *self;
        let time_left =
            this.music_total_duration.as_secs_f32() - this.audio_player.get_pos().as_secs_f32();
        let time_passed = this.music_total_duration.as_secs_f32() - time_left;
        let source_span = time_passed / this.music_total_duration.as_secs_f32();
        let traget_span = source_span * 100.0;
        this.music_progress = traget_span;
        self.extract_samples();
        Task::none()
    }

    fn handle_drop(&mut self, result: Result<PathBuf, Error>) -> Task<Message> {
        let this = &mut *self;
        if let Ok(path) = result {
            let ext = path.extension().and_then(OsStr::to_str).unwrap();
            if ext == "mp3" || ext == "wav" || ext == "flac" {
                this.current_music = Some(path)
            } else {
                println!("What kind of file is this");
            }
        }
        this.play_music();
        this.app_state = AppState::MusicPlaying;
        Task::none()
    }

    fn handle_seek(&mut self, new_value: f32) -> Task<Message> {
        let seek_position = ((new_value - 0.0) / 100.0) * self.music_total_duration.as_secs_f32();
        let d = Duration::from_secs_f32(seek_position);
        let _ = self.audio_player.try_seek(d);
        self.music_progress = new_value;
        Task::none()
    }

    fn handle_keyboard(&mut self, e: keyboard::Event) -> Task<Message> {
        match e {
            keyboard::Event::KeyPressed { key, .. } => {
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
        }
    }

    fn view(&self) -> Element<'_, Message> {
        let waiting_text = text("Waiting for file");
        let visualizer = canvas(AudioGrid {
            samples: self.current_samples.clone(),
        })
        .width(Length::Fill)
        .height(Length::Fill);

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
                    visualizer,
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
                    iced::time::every(Duration::new(0, 10)).map(Message::UpdateProgressBar)
                }
                AppState::Idle => Subscription::none(),
            },
            keyboard::listen().map(Message::Keystroke),
        ])
    }
    fn extract_samples(&mut self) {
        let current_samples = {
            let s_lock = self.shared_samples.lock().unwrap();
            let fft_size = 1024;
            if s_lock.len() >= fft_size {
                s_lock[s_lock.len() - fft_size..].to_vec()
            } else {
                s_lock.clone()
            }
        };
        if !current_samples.is_empty() {
            self.current_samples = current_samples;
        }
    }

    fn play_music(&mut self) {
        self.audio_player.clear();
        let music_file = File::open(self.current_music.clone().unwrap()).unwrap();
        let source = Decoder::try_from(music_file).unwrap();
        let samples_clone = Arc::clone(&self.shared_samples);
        self.music_total_duration = source.total_duration().unwrap_or(Duration::new(0, 0));
        let snooper = AudioSnooper {
            inner: source,
            shared_samples: samples_clone,
        };
        self.audio_player.append(snooper);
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

#[derive(Debug, Clone)]
struct AudioGrid {
    samples: Vec<f32>,
}

impl<Message> canvas::Program<Message> for AudioGrid {
    type State = ();

    fn draw(
        &self,
        _state: &(),
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());

        if self.samples.is_empty() {
            return vec![frame.into_geometry()];
        }

        let comp_vec = f32_to_complex(&self.samples);
        let fft_vec = fft(&comp_vec);
        let usable_fft = &fft_vec[0..(fft_vec.len() / 2)];
        let num_bars = usable_fft.len();
        let bar_width = bounds.width / num_bars as f32;
        let bar_gap = 1.0;
        let chunk_size = usable_fft.len() / num_bars;
        if chunk_size > 0 {
            let color = Theme::CatppuccinMocha
                .extended_palette()
                .warning
                .strong
                .color;

            for i in 0..num_bars {
                let start = i * chunk_size;
                let end = start + chunk_size;
                let mut peak_amp = 0.0_f32;
                for j in start..end {
                    let magnitude = amp(usable_fft[j]);
                    if magnitude > peak_amp {
                        peak_amp = magnitude;
                    }
                }
                let scaled_amp = (peak_amp.sqrt() * 0.1).clamp(0.0, 1.0);
                let h = bounds.height * scaled_amp;
                let x = i as f32 * bar_width;
                let y = bounds.height - h;
                let w = 2.0; //bar_width - bar_gap;
                let bar = canvas::Path::rectangle(Point::new(x, y), Size::new(w, h));
                let col_stop = ColorStop {
                    offset: scaled_amp,
                    color: Theme::CatppuccinMocha.palette().warning,
                };
                let gradient = Linear::new(
                    Point::new(0.0, bounds.height), // Start at the bottom
                    Point::new(0.0, 0.0),           // End at the top
                )
                // Stop offsets must be strictly between 0.0 and 1.0
                .add_stop(0.0, Theme::CatppuccinMocha.palette().success) // Green at the bottom
                .add_stop(0.5, Theme::CatppuccinMocha.palette().warning) // Yellow in the middle
                .add_stop(0.7, Theme::CatppuccinMocha.palette().danger);

                // let g = Gradient::Linear(gradient::Linear {
                //     start: Point { x: 0.0, y: 0.0 },
                //     end: Point {
                //         x: bounds.height,
                //         y: bounds.width,
                //     },
                //     stops: [
                //         Some(col_stop),
                //         Some(col_stop),
                //         Some(col_stop),
                //         Some(col_stop),
                //         Some(col_stop),
                //         Some(col_stop),
                //         Some(col_stop),
                //         Some(col_stop),
                //     ],
                // });
                frame.fill(&bar, gradient);
            }
        }

        vec![frame.into_geometry()]
    }
}
