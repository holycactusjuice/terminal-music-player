use std::{
    env, fs, io,
    sync::{
        Arc,
        atomic::{AtomicU8, AtomicU32, Ordering::Relaxed},
        mpsc::channel,
    },
    thread,
};

use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind};
use player::{
    decode::AudioSource,
    error::PlayerError,
    playback::Playback,
    state::PlaybackState::{self, Idle, Paused, Playing, Quit},
};
use ratatui::{
    DefaultTerminal, Frame,
    buffer::Buffer,
    layout::{Constraint, Layout, Rect},
    style::{
        Modifier, Style, Stylize,
        palette::tailwind::{BLUE, SLATE},
    },
    symbols::border,
    text::{Line, Text},
    widgets::{Block, List, ListItem, ListState, Paragraph, StatefulWidget, Widget},
};

const QUEUE_DEPTH: u32 = 20;

const SELECTED_STYLE: Style = Style::new().bg(SLATE.c800).add_modifier(Modifier::BOLD);

fn main() -> Result<(), PlayerError> {
    let args: Vec<String> = env::args().collect();
    let file = args.get(1).ok_or(PlayerError::MissingArgument)?;

    let mut audio_source = AudioSource::new(file)?;

    let (tx, rx) = channel::<Vec<f32>>();

    let state = Arc::new(AtomicU8::new(Idle as u8));
    let state_player = Arc::clone(&state);

    let queue_count = Arc::new(AtomicU32::new(0));

    let pb = Playback::new(audio_source.sample_rate(), rx, Arc::clone(&queue_count))?;

    let _th_player = thread::spawn(move || {
        let state = state_player;
        let queue_count = Arc::clone(&queue_count);
        loop {
            if queue_count.load(Relaxed) >= QUEUE_DEPTH {
                continue;
            }
            match audio_source.next_chunk().expect("error reading next chunk") {
                Some(chunk) => {
                    let _ = tx.send(chunk);
                    queue_count.fetch_add(1, Relaxed);
                }
                None => state.store(Idle as u8, Relaxed),
            }
        }
    });

    let mut app = App::new(file.to_string(), state, pb);
    app.load_library("../tracks".to_string());
    let _ = ratatui::run(|terminal| app.run(terminal));
    Ok(())
}

#[derive(Default)]
pub struct Library {
    state: ListState,
    tracks: Vec<String>,
}

pub struct App {
    track: String,
    state: Arc<AtomicU8>,
    playback: Playback,
    library: Library,
}

impl App {
    pub fn new(track: String, state: Arc<AtomicU8>, playback: Playback) -> Self {
        Self {
            track,
            state,
            playback,
            library: Library::default(),
        }
    }

    pub fn run(&mut self, terminal: &mut DefaultTerminal) -> io::Result<()> {
        while self.state() != Quit {
            terminal.draw(|frame| self.draw(frame))?;
            self.handle_events()?;
        }
        Ok(())
    }

    fn draw(&mut self, frame: &mut Frame) {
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
            KeyCode::Up => self.select_prev(),
            KeyCode::Down => self.select_next(),
            KeyCode::Enter => self.play_selected(),
            _ => {}
        }
    }

    fn toggle_play(&mut self) {
        match self.state() {
            Paused | Idle => {
                self.play();
            }
            Playing => {
                self.pause();
            }
            _ => {}
        }
    }

    fn load_library(&mut self, dir: String) -> Result<(), PlayerError> {
        for entry in fs::read_dir(dir)? {
            let path = entry?.path();
            if path.is_file() && path.extension().unwrap() == "mp3" {
                self.library.tracks.push(path.to_str().unwrap().to_string());
            }
        }
        Ok(())
    }

    fn state(&self) -> PlaybackState {
        PlaybackState::from(self.state.load(Relaxed))
    }

    fn set_state(&mut self, state: PlaybackState) {
        self.state.store(state as u8, Relaxed);
    }

    fn exit(&mut self) {
        self.set_state(Quit);
    }

    fn play(&mut self) {
        self.set_state(Playing);
        let _ = self.playback.play();
    }

    fn pause(&mut self) {
        self.set_state(Paused);
        let _ = self.playback.pause();
    }

    fn select_next(&mut self) {
        self.library.state.select_next();
    }

    fn select_prev(&mut self) {
        self.library.state.select_previous();
    }

    fn play_selected(&mut self) {
        unimplemented!();
    }

    fn render_library(&mut self, area: Rect, buf: &mut Buffer) {
        let block = Block::new().title(Line::raw("library").centered());

        let tracks: Vec<ListItem> = self
            .library
            .tracks
            .iter()
            .enumerate()
            .map(|(i, track)| ListItem::from(format!("{i}. {track}")))
            .collect();

        let list = List::new(tracks)
            .block(block)
            .highlight_style(SELECTED_STYLE)
            .highlight_symbol("> ");

        StatefulWidget::render(list, area, buf, &mut self.library.state);
    }

    fn render_status(&mut self, area: Rect, buf: &mut Buffer) {
        let playing_text = Text::from(vec![Line::from(vec![
            format!("{}: ", self.state().as_str()).into(),
            self.track.to_string().yellow(),
        ])]);
        Widget::render(playing_text, area, buf);
    }
}

impl Widget for &mut App {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let title = Line::from(" terminal music player! ".bold());
        let instructions = Line::from(vec![
            " Play/Pause ".into(),
            "<Space>".blue().bold(),
            " Quit ".into(),
            "<Q> ".blue().bold(),
        ]);
        let wrapper = Block::bordered()
            .title(title.centered())
            .title_bottom(instructions.centered())
            .border_set(border::THICK);

        let inner_area = wrapper.inner(area);

        let main_layout = Layout::vertical([Constraint::Length(2), Constraint::Fill(1)]);
        let [body_area, library_area] = inner_area.layout(&main_layout);

        wrapper.render(area, buf);
        self.render_status(body_area, buf);
        self.render_library(library_area, buf);
    }
}
