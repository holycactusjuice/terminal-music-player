use std::{
    env,
    sync::{
        Arc,
        atomic::{AtomicU8, AtomicU32, Ordering},
        mpsc::channel,
    },
    thread,
};

use player::{
    decode::AudioSource, error::PlayerError, input::Input, playback::Playback, state::PlaybackState,
};

const QUEUE_DEPTH: u32 = 20;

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

    let app = Input::new(state);
    app.run()
}
