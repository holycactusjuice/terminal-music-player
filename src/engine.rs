use std::{
    fs, io,
    path::Path,
    sync::{
        Arc, Barrier, Mutex,
        atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering::Relaxed},
        mpsc::channel,
    },
    thread::{self},
};

use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind};
use ratatui::{
    DefaultTerminal, Frame,
    buffer::Buffer,
    layout::{Constraint, Layout, Rect},
    style::{Modifier, Style, Stylize, palette::material::LIGHT_GREEN},
    symbols::border,
    text::{Line, Text},
    widgets::{Block, List, ListItem, ListState, StatefulWidget, Widget},
};

use crate::{
    decode::AudioWriter,
    error::PlayerError,
    playback::Playback,
    state::PlaybackState::{self, Idle, Paused, Playing, Quit},
};

const SELECTED_STYLE: Style = Style::new()
    .bg(LIGHT_GREEN.c50)
    .add_modifier(Modifier::BOLD);

#[derive(Debug)]
pub enum EngineError {}

#[derive(Debug)]
pub struct Track {
    id: u32,
    path: String,
    title: String,
    artist: String,
}

#[derive(Default)]
pub struct Library {
    id_counter: u32,
    state: ListState,
    tracks: Vec<Track>,
}

impl Library {
    fn next_id(&mut self) -> u32 {
        let next_id = self.id_counter;
        self.id_counter += 1;
        next_id
    }

    fn add(&mut self, mut track: Track) {
        track.id = self.next_id();
        self.tracks.push(track);
    }
}

pub struct Engine {
    active_track: Arc<Mutex<Option<String>>>,
    state: Arc<AtomicU8>,
    playback: Playback,
    library: Library,
    skip_flag: Arc<AtomicBool>,
    barrier: Arc<Barrier>,
}

const QUEUE_DEPTH: u32 = 20;
const DEFAULT_SAMPLE_RATE: u32 = 44100;
const SUPPORTED_EXTENSIONS: &[&str] = &["mp3", "wav"];

impl Engine {
    pub fn new() -> Self {
        let active_track = Arc::new(Mutex::new(None));

        let (tx_data, rx_data) = channel::<Vec<f32>>();
        let data_queue_count = Arc::new(AtomicU32::new(0));

        let state = Arc::new(AtomicU8::new(Idle as u8));

        let skip_flag = Arc::new(AtomicBool::new(false));
        let barrier = Arc::new(Barrier::new(3));

        let playback = Playback::new(
            DEFAULT_SAMPLE_RATE,
            rx_data,
            Arc::clone(&data_queue_count),
            Arc::clone(&skip_flag),
            Arc::clone(&barrier),
        )
        .expect("error creating playback");

        let mut writer = AudioWriter::new(
            Arc::clone(&active_track),
            Arc::clone(&state),
            tx_data,
            Arc::clone(&data_queue_count),
            QUEUE_DEPTH,
            Arc::clone(&skip_flag),
            Arc::clone(&barrier),
        );

        let _audio_writer_handle = thread::spawn(move || {
            writer.run_decode_loop();
        });

        Self {
            active_track,
            state,
            playback,
            library: Library::default(),
            skip_flag,
            barrier,
        }
    }

    pub fn run(&mut self, terminal: &mut DefaultTerminal) -> io::Result<()> {
        while self.state() != Quit {
            terminal.draw(|frame| self.draw(frame))?;
            self.handle_events()?;
        }
        Ok(())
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
            KeyCode::Char('k') => self.select_prev(),
            KeyCode::Char('j') => self.select_next(),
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

    pub fn load_library(&mut self, dir: String) -> Result<(), PlayerError> {
        for entry in fs::read_dir(dir)? {
            let path = entry?.path();
            let ext = path.extension().unwrap();
            if path.is_file() && SUPPORTED_EXTENSIONS.contains(&ext.to_str().unwrap()) {
                let path = path.to_str().unwrap().to_string();
                let title = path
                    .split("/")
                    .last()
                    .unwrap()
                    .split(".")
                    .next()
                    .unwrap()
                    .to_string();
                self.library.add(Track {
                    id: 0,
                    path,
                    title,
                    artist: String::from("artist"),
                });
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

    fn skip(&mut self) {
        self.skip_flag.store(true, Relaxed);
        self.play();
        self.barrier.wait();

        self.skip_flag.store(false, Relaxed);
        self.barrier.wait();
    }

    fn change_track(&mut self) {
        if let Some(i) = self.library.state.selected() {
            let mut track = self.active_track.lock().expect("error unlocking mutex");
            *track = Some(
                self.library
                    .tracks
                    .get(i)
                    .expect("error indexing tracks")
                    .path
                    .clone(),
            );
        }
    }

    fn play_selected(&mut self) {
        self.change_track();
        self.skip();
    }
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine {
    fn draw(&mut self, frame: &mut Frame) {
        frame.render_widget(self, frame.area());
    }

    fn render_library(&mut self, area: Rect, buf: &mut Buffer) {
        let block = Block::new().title(Line::raw("library").centered());

        let tracks: Vec<ListItem> = self
            .library
            .tracks
            .iter()
            .enumerate()
            .map(|(i, track)| ListItem::from(format!("{i}. {}", track.title)))
            .collect();

        let list = List::new(tracks)
            .block(block)
            .highlight_style(SELECTED_STYLE)
            .highlight_symbol("> ");

        StatefulWidget::render(list, area, buf, &mut self.library.state);
    }

    fn render_status(&mut self, area: Rect, buf: &mut Buffer) {
        let guard = self.active_track.lock().expect("error unlocking mutex");
        let track = match guard.as_ref() {
            Some(track) => track,
            None => "nothing playing!",
        };
        let playing_text = Text::from(vec![Line::from(vec![
            format!("{}: ", self.state().as_str()).into(),
            track.to_string().yellow(),
        ])]);
        Widget::render(playing_text, area, buf);
    }
}

impl Widget for &mut Engine {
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
