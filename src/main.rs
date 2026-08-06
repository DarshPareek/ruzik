use std::ffi::OsStr;
use std::fs::File;
use std::num::NonZero;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use std::{default, io};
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

use crate::fft::{amp, apply_hann, complex_to_f32, f32_to_complex, fft};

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
    local_buffer: Vec<f32>, // Add a local buffer
}

impl<I: Source> Iterator for AudioSnooper<I> {
    type Item = I::Item;

    fn next(&mut self) -> Option<Self::Item> {
        let sample = self.inner.next()?;
        self.local_buffer.push(sample);
        if self.local_buffer.len() >= 1024 {
            if let Ok(mut buf) = self.shared_samples.lock() {
                buf.extend(self.local_buffer.drain(..));
                if buf.len() > 4096 {
                    let excess = buf.len() - 4096;
                    buf.drain(0..excess);
                }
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
    theme: Theme,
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
                theme: Theme::custom(
                    "App Theme",
                    iced::theme::Palette {
                        background: Color::from_linear_rgba(0.0, 0.0, 0.0, 1.0),
                        text: Color::from_linear_rgba(1.0, 1.0, 1.0, 1.0),
                        primary: Color::from_linear_rgba(0.0, 0.0, 1.0, 1.0),
                        success: Color::from_linear_rgba(0.0, 1.0, 0.0, 1.0),
                        warning: Color::from_linear_rgba(1.0, 0.5, 0.0, 1.0),
                        danger: Color::from_linear_rgba(1.0, 0.0, 0.0, 1.0),
                    },
                ),
            },
            Task::none(),
        )
    }
    fn set_theme(&self) -> Theme {
        self.theme.clone()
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
        let waiting_text = text("Waiting for file").color(self.theme.palette().text);
        let visualizer = canvas(AudioGrid {
            samples: self.current_samples.clone(),
        })
        .width(Length::Fill)
        .height(Length::Fill);

        let b = button(text("Pick Music").center().size(20))
            .on_press(Message::PickingMusic)
            .style(|_, _| Style {
                background: Some(Background::Color(self.theme.palette().background)),
                text_color: self.theme.palette().text,
                border: Border {
                    color: self.theme.palette().primary,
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
            .style(|_| iced::widget::container::Style {
                text_color: Some(self.theme.palette().text),
                background: Some(Background::Color(self.theme.palette().background)),
                border: Border::default(),
                shadow: Shadow::default(),
                snap: true,
            });

        container(column![window, pb].spacing(10))
            .width(Length::Fill)
            .height(Length::Fill) // <-- THIS KEEPS IT ON SCREEN
            .padding(Padding {
                top: 0.0,
                right: 5.0,
                bottom: 10.0, // Give it breathing room at the bottom
                left: 5.0,
            })
            .into()
    }

    fn progress_bar(&self) -> Element<'_, Message> {
        let pb = slider(0.0..=100.0, self.music_progress, Message::Seeking)
            .width(Length::Fill)
            .style(|_theme, _status| iced::widget::slider::Style {
                rail: Rail {
                    backgrounds: (
                        Background::Color(self.theme.palette().primary),
                        Background::Color(self.theme.palette().background),
                    ),
                    width: 20.0,
                    border: Border::default(),
                },
                handle: Handle {
                    shape: HandleShape::Rectangle {
                        width: 0,
                        border_radius: Radius::default(),
                    },
                    background: Background::Color(Color::TRANSPARENT),
                    border_width: 0.0,
                    border_color: Color::TRANSPARENT,
                },
            });

        container(pb)
            .width(Length::Fill)
            .height(25)
            .padding(Padding {
                top: 4.0,
                right: 3.0,
                bottom: 2.0,
                left: 2.0,
            })
            .style(|_theme| iced::widget::container::Style {
                border: Border {
                    color: self.theme.palette().warning,
                    width: 2.0,
                    radius: Radius::default(),
                },
                background: Some(Background::Color(Color::TRANSPARENT)),
                ..Default::default()
            })
            .into()
    }
    fn subscription_to_update_progress_bar(&self) -> Subscription<Message> {
        Subscription::batch(vec![
            match self.app_state {
                AppState::MusicPlaying => {
                    iced::time::every(Duration::from_millis(16)).map(Message::UpdateProgressBar)
                }
                AppState::Idle => Subscription::none(),
            },
            keyboard::listen().map(Message::Keystroke),
        ])
    }
    fn extract_samples(&mut self) {
        let current_samples = {
            let s_lock = self.shared_samples.lock().unwrap();
            let fft_size = 8192;
            if s_lock.len() >= fft_size {
                s_lock[s_lock.len() - fft_size..].to_vec()
            } else {
                s_lock.clone()
            }
        };
        if !current_samples.is_empty() {
            let mut avg_arr: Vec<f32> = vec![];
            for i in 0..current_samples.len() - 1 {
                avg_arr.push((current_samples[i] + current_samples[i + 1]) / 2.0);
            }
            self.current_samples = avg_arr;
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
            local_buffer: Vec::default(),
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
        .theme(App::set_theme)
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
        let mut samples = self.samples.clone();
        apply_hann(&mut samples);
        let comp_vec = f32_to_complex(&samples);
        let fft_vec = fft(&comp_vec);
        let usable_fft = fft_vec.clone();
        let mut sf = 1.0;
        let ef = usable_fft.len() / 2;
        let multiplier = 1.06;
        let mut m = 0;
        let mut max_amp = 1.0;
        while sf < ef as f32 {
            m += 1;
            if amp(usable_fft[sf.ceil() as usize - 1]) > max_amp {
                max_amp = amp(usable_fft[sf.ceil() as usize - 1]);
            }
            sf = (sf * multiplier).ceil();
        }
        let num_bars = m;
        let bar_gap: f32 = 1.0;
        let bar_width = bounds.width / (num_bars as f32);
        let chunk_size = usable_fft.len() / num_bars;
        if chunk_size > 0 {
            sf = 1.0;
            m = 0;
            while sf < ef as f32 {
                let mut q = sf.ceil() as usize;
                let mut a = 0.0;
                while q < (sf * multiplier).ceil() as usize {
                    if q >= usable_fft.len() {
                        break;
                    }
                    let b = amp(usable_fft[q]);
                    if b > a {
                        a = b;
                    }
                    q += 1;
                }
                let scaled_amp = (a / max_amp);
                // println!("{scaled_amp}");
                let h = bounds.height / 2.0 * scaled_amp;
                let x = m as f32 * (bar_width + bar_gap);
                let y = bounds.height - h;
                let w = bar_width;
                let bar = canvas::Path::rectangle(Point::new(x, y), Size::new(w, h));
                let gradient = Linear::new(Point::new(0.0, bounds.height), Point::new(0.0, 0.0))
                    .add_stop(0.0, Color::from_rgb(1.0, 0.0, 0.0)) // Green at the bottom
                    .add_stop(0.3, Color::from_rgb(0.5, 0.5, 0.5)) // Yellow in the middle
                    .add_stop(0.7, Color::from_rgb(0.0, 1.0, 1.0));
                frame.fill(&bar, gradient);
                m += 1;
                sf = (sf * multiplier).ceil();
            }
        }

        vec![frame.into_geometry()]
    }
}
