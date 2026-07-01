use super::App;

use iced::keyboard;
use iced::keyboard::Key;
use iced::keyboard::key::Named;

use std::ffi::OsStr;
use std::time::Duration;

use crate::AppState::MusicPlaying;

use super::AppState;

use super::Error;

use std::path::PathBuf;

use super::Message;

use iced::Task;

impl App {
    pub(crate) fn update_progress_bar(&mut self) -> Task<Message> {
        let this = &mut *self;
        let time_left =
            this.music_total_duration.as_secs_f32() - this.audio_player.get_pos().as_secs_f32();
        let time_passed = this.music_total_duration.as_secs_f32() - time_left;
        let source_span = time_passed / this.music_total_duration.as_secs_f32();
        let traget_span = source_span * 100.0;
        this.music_progress = traget_span;
        Task::none()
    }

    pub(crate) fn handle_drop(&mut self, result: Result<PathBuf, Error>) -> Task<Message> {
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

    pub(crate) fn handle_seek(&mut self, new_value: f32) -> Task<Message> {
        let seek_position = ((new_value - 0.0) / 100.0) * self.music_total_duration.as_secs_f32();
        let d = Duration::from_secs_f32(seek_position);
        let _ = self.audio_player.try_seek(d);
        self.music_progress = new_value;
        Task::none()
    }

    pub(crate) fn handle_keyboard(&mut self, e: keyboard::Event) -> Task<Message> {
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
}
