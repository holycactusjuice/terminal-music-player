use std::{
    env,
    sync::{
        Arc,
        atomic::{AtomicU8, AtomicU32, Ordering},
        mpsc::channel,
    },
    thread,
};

use player::decode::AudioSource;
use player::error::PlayerError;
use player::playback::Playback;

use crossterm::event;

const QUEUE_DEPTH: u32 = 20;

#[repr(u8)]
enum PlaybackState {
    Idle = 0,
    Playing = 1,
    Paused = 2,
    Quit = 3,
    Unknown = u8::MAX,
}

impl PlaybackState {
    fn from(v: u8) -> Self {
        match v {
            0 => Self::Idle,
            1 => Self::Playing,
            2 => Self::Paused,
            3 => Self::Quit,
            _ => Self::Unknown,
        }
    }
}

fn main() -> Result<(), PlayerError> {
    let args: Vec<String> = env::args().collect();
    let file = args.get(1).ok_or(PlayerError::MissingArgument)?;

    let mut audio_source = AudioSource::new(file)?;

    let (tx, rx) = channel::<Vec<f32>>();

    let state = Arc::new(AtomicU8::new(PlaybackState::Idle as u8));
    let state_player = Arc::clone(&state);
    let state_playback = Arc::clone(&state);

    let queue_count = Arc::new(AtomicU32::new(0));

    let pb = Playback::new(audio_source.sample_rate(), rx, Arc::clone(&queue_count))?;

    let _th_player = thread::spawn(move || {
        let state = state_player;
        let queue_count = Arc::clone(&queue_count);
        loop {
            if queue_count.load(Ordering::Relaxed) >= QUEUE_DEPTH {
                continue;
            }
            if state.load(Ordering::Relaxed) == PlaybackState::Quit as u8 {
                break;
            }
            match audio_source.next_chunk().expect("error reading next chunk") {
                Some(chunk) => {
                    let _ = tx.send(chunk);
                    queue_count.fetch_add(1, Ordering::Relaxed);
                }
                None => state.store(PlaybackState::Idle as u8, Ordering::Relaxed),
            }
        }
    });

    let _th_playback_state = thread::spawn(move || {
        let state = state_playback;
        loop {
            let _ = match PlaybackState::from(state.load(Ordering::Relaxed)) {
                PlaybackState::Paused => pb.pause(),
                PlaybackState::Playing => pb.play(),
                _ => Ok(()),
            };
        }
    });

    input_loop(state)
}

fn input_loop(state: Arc<AtomicU8>) -> Result<(), PlayerError> {
    let _ = crossterm::terminal::enable_raw_mode();
    while let Some(key_event) = event::read()?.as_key_press_event() {
        match key_event.code.as_char().expect("error reading char") {
            ' ' => {
                println!("pausing");
                state.store(
                    match PlaybackState::from(state.load(Ordering::Relaxed)) {
                        PlaybackState::Playing => PlaybackState::Paused,
                        PlaybackState::Paused => PlaybackState::Playing,
                        PlaybackState::Idle => PlaybackState::Playing,
                        _ => unreachable!("not playing or paused or idle"),
                    } as u8,
                    Ordering::Relaxed,
                );
            }
            'q' => {
                state.store(PlaybackState::Quit as u8, Ordering::Relaxed);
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
