use std::{
    env, io,
    sync::{
        Arc,
        atomic::{AtomicU8, AtomicU32, Ordering},
        mpsc::channel,
    },
    thread,
};

use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, MediaKeyCode::Play};
use player::{
    decode::AudioSource,
    error::PlayerError,
    input::Input,
    playback::{self, Playback},
    state::PlaybackState,
};
use ratatui::{
    DefaultTerminal, Frame,
    buffer::Buffer,
    layout::Rect,
    style::Stylize,
    symbols::border,
    text::{Line, Text},
    widgets::{Block, Paragraph, Widget},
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

    let mut app = App::new(file.to_string(), state, pb);
    let _ = ratatui::run(|terminal| app.run(terminal));
    Ok(())
}

pub struct App {
    track: String,
    state: Arc<AtomicU8>,
    playback: Playback,
}

impl App {
    pub fn new(track: String, state: Arc<AtomicU8>, playback: Playback) -> Self {
        Self {
            track,
            state,
            playback,
        }
    }

    pub fn run(&mut self, terminal: &mut DefaultTerminal) -> io::Result<()> {
        // let state = Arc::clone(&self.state);
        // let _th_playback_state = thread::spawn(move || {
        //     loop {
        //         let _ = match PlaybackState::from(state.load(Ordering::Relaxed)) {
        //             PlaybackState::Paused => pb.pause(),
        //             PlaybackState::Playing => pb.play(),
        //             _ => Ok(()),
        //         };
        //     }
        // });
        while self.state.load(Ordering::Relaxed) != PlaybackState::Quit as u8 {
            terminal.draw(|frame| self.draw(frame))?;
            self.handle_events()?;
        }
        Ok(())
    }

    fn draw(&self, frame: &mut Frame) {
        frame.render_widget(self, frame.area());
    }

    fn handle_events(&mut self) -> io::Result<()> {
        match event::read()? {
            Event::Key(key_event) if key_event.kind == KeyEventKind::Press => {
                self.handle_key_event(key_event)
            }
            _ => {}
        };
        Ok(())
    }

    fn handle_key_event(&mut self, key_event: KeyEvent) {
        match key_event.code {
            KeyCode::Char('q') => self.exit(),
            KeyCode::Char(' ') => self.toggle_play(),
            _ => {}
        }
    }

    fn toggle_play(&mut self) {
        match self.state() {
            PlaybackState::Paused | PlaybackState::Idle => {
                self.set_state(PlaybackState::Playing);
                self.playback.play();
            }
            PlaybackState::Playing => {
                self.set_state(PlaybackState::Paused);
                self.playback.pause();
            }
            _ => {}
        }
    }

    fn state(&self) -> PlaybackState {
        PlaybackState::from(self.state.load(Ordering::Relaxed))
    }

    fn exit(&mut self) {
        self.set_state(PlaybackState::Quit);
    }

    fn set_state(&mut self, state: PlaybackState) {
        self.state.store(state as u8, Ordering::Relaxed);
    }
}

impl Widget for &App {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let title = Line::from("terminal music player!".bold());
        let instructions = Line::from(vec![
            " Play/Pause ".into(),
            "<Space>".blue().bold(),
            " Quit ".into(),
            "<Q> ".blue().bold(),
        ]);
        let block = Block::bordered()
            .title(title.centered())
            .title_bottom(instructions.centered())
            .border_set(border::THICK);
        let playing_text = Text::from(vec![Line::from(vec![
            "Playing: ".into(),
            self.track.to_string().yellow(),
        ])]);

        Paragraph::new(playing_text)
            .centered()
            .block(block)
            .render(area, buf);
    }
}
