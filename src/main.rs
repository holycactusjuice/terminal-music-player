use std::{
    env, fs, io,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU8, AtomicU32, Ordering::Relaxed},
        mpsc::channel,
    },
    thread,
};

use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind};
use player::{
    decode::AudioWriter,
    error::PlayerError,
    playback::Playback,
    state::PlaybackState::{self, Idle, Paused, Playing, Quit},
};
use ratatui::{
    DefaultTerminal, Frame,
    buffer::Buffer,
    layout::{Constraint, Layout, Rect},
    style::{Modifier, Style, Stylize, palette::tailwind::SLATE},
    symbols::border,
    text::{Line, Text},
    widgets::{Block, List, ListItem, ListState, StatefulWidget, Widget},
};

const QUEUE_DEPTH: u32 = 20;
const DEFAULT_SAMPLE_RATE: u32 = 44100;

const SELECTED_STYLE: Style = Style::new().bg(SLATE.c800).add_modifier(Modifier::BOLD);

fn main() -> Result<(), PlayerError> {
    let args: Vec<String> = env::args().collect();
    let dir = args.get(1).ok_or(PlayerError::MissingArgument)?;

    let active_track = Arc::new(Mutex::new(None));

    let mut writer = AudioWriter::new(Arc::clone(&active_track));

    let (tx_data, rx_data) = channel::<Vec<f32>>();
    let data_queue_count = Arc::new(AtomicU32::new(0));

    let state = Arc::new(AtomicU8::new(Idle as u8));
    let state_player = Arc::clone(&state);

    let pb = Playback::new(DEFAULT_SAMPLE_RATE, rx_data, Arc::clone(&data_queue_count))?;

    let _th_player = thread::spawn(move || {
        let state = state_player;
        let queue_count = Arc::clone(&data_queue_count);
        loop {
            let _ = writer.load_track();
            if queue_count.load(Relaxed) >= QUEUE_DEPTH {
                continue;
            }
            match writer.next_chunk().expect("error reading next chunk") {
                Some(chunk) => {
                    let _ = tx_data.send(chunk);
                    queue_count.fetch_add(1, Relaxed);
                }
                None => state.store(Idle as u8, Relaxed),
            }
        }
    });

    let mut app = App::new(active_track, state, pb);
    let _ = app.load_library(dir.to_string());
    let _ = ratatui::run(|terminal| app.run(terminal));
    Ok(())
}

#[derive(Default)]
pub struct Library {
    state: ListState,
    tracks: Vec<String>,
}

pub struct App {
    track: Arc<Mutex<Option<String>>>,
    state: Arc<AtomicU8>,
    playback: Playback,
    library: Library,
}

impl App {
    pub fn new(
        track: Arc<Mutex<Option<String>>>,
        state: Arc<AtomicU8>,
        playback: Playback,
    ) -> Self {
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
        if let Some(i) = self.library.state.selected() {
            let mut track = self.track.lock().expect("error unlocking mutex");
            *track = Some(
                self.library
                    .tracks
                    .get(i)
                    .expect("error indexing tracks")
                    .into(),
            );
        }
        self.play();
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
        // let guard = self.track.lock().expect("error unlocking mutex");
        // let track = match guard.as_ref() {
        //     Some(track) => track,
        //     None => "nothing playing!",
        // };
        let playing_text = Text::from(vec![Line::from(vec![
            format!("{}: ", self.state().as_str()).into(),
            // track.to_string().yellow(),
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
