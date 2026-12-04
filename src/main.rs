use std::{
    env,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc::channel,
    },
    thread,
};

use player::decode::AudioSource;
use player::error::PlayerError;
use player::playback::Playback;

use crossterm::event;

const QUEUE_DEPTH: u32 = 20;

fn main() -> Result<(), PlayerError> {
    let args: Vec<String> = env::args().collect();
    let file = args.get(1).ok_or(PlayerError::MissingArgument)?;

    let mut audio_source = AudioSource::new(file)?;

    let (tx, rx) = channel::<Vec<f32>>();
    let finished = Arc::new(AtomicBool::new(false));
    let finished_cb = Arc::clone(&finished);

    let quit = Arc::new(AtomicBool::new(false));
    let quit_cb = Arc::clone(&quit);
    let quit_player = Arc::clone(&quit);

    let queue_count = Arc::new(AtomicU32::new(0));

    let pb = Playback::new(
        audio_source.sample_rate(),
        quit_cb,
        finished_cb,
        rx,
        Arc::clone(&queue_count),
    )?;

    let paused = Arc::new(AtomicBool::new(false));
    let paused_th = Arc::clone(&paused);

    let th_player = thread::spawn(move || {
        let queue_count = Arc::clone(&queue_count);
        loop {
            if queue_count.load(Ordering::Relaxed) >= QUEUE_DEPTH {
                continue;
            }
            if quit_player.load(Ordering::Relaxed) {
                break;
            }
            match audio_source.next_chunk().expect("error reading next chunk") {
                Some(chunk) => {
                    let _ = tx.send(chunk);
                    let count = queue_count.fetch_add(1, Ordering::Relaxed);
                }
                None => break,
            }
        }
    });

    let th_playback_state = thread::spawn(move || {
        loop {
            if paused_th.load(Ordering::Relaxed) {
                let _ = pb.pause();
            } else {
                let _ = pb.play();
            }
        }
    });

    let _ = input_loop(paused, quit);

    Ok(())
}

fn input_loop(paused: Arc<AtomicBool>, quit: Arc<AtomicBool>) -> Result<(), PlayerError> {
    let _ = crossterm::terminal::enable_raw_mode();
    while let Some(key_event) = event::read()?.as_key_press_event() {
        match key_event.code.as_char().expect("error reading char") {
            ' ' => {
                println!("pausing");
                paused.store(!paused.load(Ordering::Relaxed), Ordering::Relaxed);
            }
            'q' => {
                quit.store(true, Ordering::Relaxed);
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
