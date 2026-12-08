use std::{
    io,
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
    layout::{Constraint, Flex, Layout, Rect},
    style::{Color, Stylize},
    symbols::border,
    text::{self, Line, Text},
    widgets::{Block, Widget},
};

use crate::{
    decode::AudioWriter,
    error::PlayerError,
    playback::Playback,
    state::PlaybackState::{self, Idle, Paused, Playing, Quit},
    track::{Library, Track},
};

#[derive(Debug)]
pub enum EngineError {}

const QUEUE_DEPTH: u32 = 20;
const DEFAULT_SAMPLE_RATE: u32 = 44100;

pub struct Engine {
    active_track: Arc<Mutex<Option<Track>>>,
    state: Arc<AtomicU8>,
    playback: Playback,
    library: Library,
    skip_flag: Arc<AtomicBool>,
    barrier: Arc<Barrier>,
}

impl Engine {
    pub fn new() -> Self {
        let active_track: Arc<Mutex<Option<Track>>> = Arc::new(Mutex::new(None));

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

        let library = Library::new(Arc::clone(&active_track));

        Self {
            active_track,
            state,
            playback,
            library,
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
            KeyCode::Char('s') => self.stop(),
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
        let _ = self.library.add_dir(&dir);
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
        self.library.select_next();
    }

    fn select_prev(&mut self) {
        self.library.select_prev();
    }

    fn skip(&mut self) {
        self.skip_flag.store(true, Relaxed);
        self.play();
        self.barrier.wait();

        self.skip_flag.store(false, Relaxed);
        self.barrier.wait();
    }

    fn play_selected(&mut self) {
        self.library.update_active_track();
        self.skip();
    }

    fn stop(&mut self) {
        self.library.deselect();
        self.skip();
        self.set_state(Idle);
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
        let inner = Layout::vertical([Constraint::Percentage(90)])
            .flex(ratatui::layout::Flex::Center)
            .areas::<1>(area)[0];
        let inner = Layout::horizontal([Constraint::Percentage(90)])
            .flex(ratatui::layout::Flex::Center)
            .areas::<1>(inner)[0];
        let wrapper = Block::bordered().border_set(border::THICK);
        let wrapper_inner = wrapper.inner(inner);
        wrapper.render(inner, buf);
        self.library.render(wrapper_inner, buf);
    }

    fn render_status(&mut self, area: Rect, buf: &mut Buffer) {
        let guard = self.active_track.lock().expect("error unlocking mutex");
        let track = match guard.as_ref() {
            Some(track) => &track.title,
            None => "nothing playing!",
        };
        let playing_text = Text::from(vec![Line::from(vec![
            format!("{}: ", self.state().as_str()).into(),
            track.to_string().yellow(),
        ])]);
        Widget::render(playing_text, area, buf);
    }

    fn render_player(area: Rect, buf: &mut Buffer, track: Track) {
        let area = Layout::horizontal([Constraint::Percentage(60)])
            .flex(Flex::Center)
            .areas::<1>(area)[0];
        let area = Layout::vertical([Constraint::Percentage(80)])
            .flex(Flex::Center)
            .areas::<1>(area)[0];
        let [art_area, text_area, control_area] = area.layout(&Layout::vertical([
            Constraint::Ratio(5, 8),
            Constraint::Ratio(1, 8),
            Constraint::Ratio(2, 8),
        ]));

        let art_block = Block::new().bg(Color::Red);
        let text_block = Block::new().title(Line::raw(track.title).centered());
        let control_block = Block::new().bg(Color::Blue);

        Widget::render(art_block, art_area, buf);
        Widget::render(text_block, text_area, buf);
        Widget::render(control_block, control_area, buf);
    }

    fn render_player_outer(&mut self, area: Rect, buf: &mut Buffer) {
        let inner = Layout::vertical([Constraint::Percentage(90)])
            .flex(Flex::Center)
            .areas::<1>(area)[0];
        let inner = Layout::horizontal([Constraint::Percentage(90)])
            .flex(Flex::Center)
            .areas::<1>(inner)[0];
        let wrapper = Block::bordered().border_set(border::THICK);
        let wrapper_inner = wrapper.inner(inner);
        wrapper.render(inner, buf);

        let guard = self.active_track.lock().expect("error unlocking mutex");
        let track = match guard.as_ref() {
            Some(track) => track.clone(),
            None => Track::empty(),
        };
        Engine::render_player(wrapper_inner, buf, track);
    }
}

impl Widget for &mut Engine {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let title = Line::from(" terminal music player! ".bold());
        let instructions = Line::from(vec![
            " play/pause ".into(),
            "<space>".blue().bold(),
            " up/down ".into(),
            "<k/j>".blue().bold(),
            " stop ".into(),
            "<s>".blue().bold(),
            " Quit ".into(),
            "<q> ".blue().bold(),
        ]);
        let wrapper = Block::bordered()
            .title(title.centered())
            .title_bottom(instructions.centered())
            .border_set(border::THICK);

        let inner_area = wrapper.inner(area);

        let main_layout =
            Layout::horizontal([Constraint::Percentage(60), Constraint::Percentage(40)]);
        let [library_area, player_area] = inner_area.layout(&main_layout);

        wrapper.render(area, buf);
        self.render_library(library_area, buf);
        self.render_player_outer(player_area, buf);
    }
}
