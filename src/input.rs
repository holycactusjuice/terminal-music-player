use std::sync::{
    Arc,
    atomic::{AtomicU8, Ordering},
};

use crossterm::{event, terminal};

use crate::{error::PlayerError, state::PlaybackState};

pub struct Input {
    state: Arc<AtomicU8>,
}

impl Input {
    pub fn new(state: Arc<AtomicU8>) -> Self {
        Self { state }
    }

    pub fn run(&self) -> Result<(), PlayerError> {
        let _ = terminal::enable_raw_mode();
        while let Some(key_event) = event::read()?.as_key_press_event() {
            match key_event.code.as_char().expect("error reading char") {
                ' ' => {
                    println!("pausing");
                    self.state.store(
                        match PlaybackState::from(self.state.load(Ordering::Relaxed)) {
                            PlaybackState::Playing => PlaybackState::Paused,
                            PlaybackState::Paused => PlaybackState::Playing,
                            PlaybackState::Idle => PlaybackState::Playing,
                            _ => unreachable!("not playing or paused or idle"),
                        } as u8,
                        Ordering::Relaxed,
                    );
                }
                'q' => {
                    self.state
                        .store(PlaybackState::Quit as u8, Ordering::Relaxed);
                    break;
                }
                _ => {
                    println!("unregistered char");
                }
            }
        }
        let _ = crossterm::terminal::disable_raw_mode();
        Ok(())
    }
}
