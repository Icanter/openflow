use crate::types::*;

pub struct Timeline {
    pub current_time: f64,
    pub playing: bool,
    pub zoom: f64,
}

impl Timeline {
    pub fn new() -> Self {
        Self { current_time: 0.0, playing: false, zoom: 1.0 }
    }

    pub fn seek(&mut self, time: f64, duration: f64) {
        self.current_time = time.clamp(0.0, duration);
    }

    pub fn toggle_play(&mut self) {
        self.playing = !self.playing;
    }

    pub fn step_forward(&mut self, fps: f64, duration: f64) {
        self.seek(self.current_time + 1.0 / fps, duration);
    }

    pub fn step_backward(&mut self, fps: f64, duration: f64) {
        self.seek(self.current_time - 1.0 / fps, duration);
    }
}