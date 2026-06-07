use raylib::prelude::*;
use rodio::{Decoder, Source};
use std::fs::File;
use std::io::BufReader;
use std::num::NonZero;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
mod fft;
use fft::*;
mod music;
// 1. We create a custom Wrapper that intercepts audio samples as they play
struct AudioSnooper<I> {
    inner: I,
    shared_samples: Arc<Mutex<Vec<f32>>>,
}

// 2. We implement the Iterator trait to sneakily copy the samples
// No complex trait bounds needed anymore; `Source` guarantees `Item` is `f32`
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
        self.inner.sample_rate().into()
    }
    fn total_duration(&self) -> Option<std::time::Duration> {
        self.inner.total_duration()
    }
    fn current_span_len(&self) -> Option<usize> {
        self.inner.current_span_len()
    }
}

fn main() {
    let screen_width = 800;
    let screen_height = 600;
    let (mut rl, thread) = raylib::init()
        .size(screen_width, screen_height)
        .title("Ruzik")
        .build();
    rl.set_target_fps(60);

    let mut active_player: Option<rodio::Player> = None;
    let handle = rodio::DeviceSinkBuilder::open_default_sink().expect("open default audio stream");

    let shared_samples = Arc::new(Mutex::new(Vec::<f32>::new()));
    let num_bars = 64;
    let bar_width = screen_width / num_bars;
    let mut smoothed_bars = vec![0.0_f32; num_bars as usize];
    while !rl.window_should_close() {
        if rl.is_file_dropped() {
            let dropped_files_rl = rl.load_dropped_files();
            let dropped_files = dropped_files_rl.paths();

            if let Some(first_file) = dropped_files.first() {
                let file_path = PathBuf::from(first_file);
                let ext = file_path.extension().and_then(|ext| ext.to_str());

                if ext == Some("flac") || ext == Some("mp3") {
                    println!("Playing: {:?}", file_path);
                    let file = BufReader::new(File::open(first_file).unwrap());
                    let player = rodio::Player::connect_new(&handle.mixer());

                    if let Some(pl) = &active_player {
                        pl.stop();
                    }

                    let source = Decoder::try_from(file).unwrap();
                    let samples_clone = Arc::clone(&shared_samples);

                    // Wrap the decoder in our AudioSnooper
                    let snooper = AudioSnooper {
                        inner: source,
                        shared_samples: samples_clone,
                    };

                    // player.set_volume(0.2);
                    player.append(snooper);
                    active_player = Some(player);
                }
            }
        }
        let mut d = rl.begin_drawing(&thread);
        d.clear_background(Color::BLACK);
        // 4. Extract samples and clear the buffer for the next frame
        let current_samples = {
            let s_lock = shared_samples.lock().unwrap();

            // We want exactly 2048 samples for a stable FFT (power of 2)
            let fft_size = 2048;

            if s_lock.len() >= fft_size {
                // Grab only the most recent 2048 samples
                s_lock[s_lock.len() - fft_size..].to_vec()
            } else {
                // If we haven't played enough audio yet, just take what we have
                s_lock.clone()
            }
            // Notice there is NO s_lock.clear() here!
        };

        // Now run your FFT as normal...
        let current_samples = f32_to_complex(&current_samples);
        let current_samples = fft(&current_samples);
        let current_samples = complex_to_f32(&current_samples);
        let current_samples: Vec<_> = current_samples.into_iter().step_by(2).collect();

        if active_player.is_some() {
            let usable_samples = current_samples.len() / 2;
            let chunk_size = usable_samples / num_bars as usize;

            if chunk_size > 0 {
                for i in 0..(num_bars as usize) {
                    let start = i * chunk_size;
                    let end = start + chunk_size;

                    // Find the peak amplitude in this frequency chunk
                    let mut target_amp = 0.0_f32;
                    for j in start..end {
                        let amp = current_samples[j].abs();
                        if amp > target_amp {
                            target_amp = amp;
                        }
                    }

                    // CRITICAL FIX 2: Apply Exponential Smoothing
                    // Adjust this factor between 0.01 (very sluggish) and 1.0 (instant/flickery)
                    let smoothing_factor = 0.5;
                    smoothed_bars[i] =
                        smoothed_bars[i] + (target_amp - smoothed_bars[i]) * smoothing_factor;

                    // Calculate height using the SMOOTHED value
                    // You might need to adjust the multiplier based on your FFT output scale
                    let bar_height = (smoothed_bars[i] * (screen_height as f32 / 1.5)) as i32;

                    let x = i as i32 * bar_width;

                    // CRITICAL FIX 3: Draw from the bottom up
                    let y = screen_height - bar_height;

                    d.draw_rectangle(x, y, bar_width - 2, bar_height, Color::YELLOW);
                }
            }
        } else {
            d.draw_text("Waiting for file to be dropped", 12, 12, 20, Color::WHITE);
        }
    }
}
