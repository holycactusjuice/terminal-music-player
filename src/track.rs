use std::{
    fs, io,
    path::Path,
    sync::{Arc, Mutex},
};

use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style, palette::material::LIGHT_GREEN},
    text::Line,
    widgets::{Block, List, ListItem, ListState, StatefulWidget},
};

const SUPPORTED_EXTENSIONS: &[&str] = &["mp3", "wav"];
const SELECTED_STYLE: Style = Style::new()
    .bg(LIGHT_GREEN.c50)
    .add_modifier(Modifier::BOLD);

#[derive(Debug)]
pub struct Track {
    id: u32,
    path: String,
    title: String,
    artist: String,
}

impl Track {
    pub fn from_mp3(path: &Path) -> Self {
        let path = path.to_str().unwrap().to_string();
        let title = path
            .split("/")
            .last()
            .unwrap()
            .split(".")
            .next()
            .unwrap()
            .to_string();
        Self {
            id: 0,
            path,
            title,
            artist: String::from("artist"),
        }
    }

    pub fn set_id(&mut self, id: u32) {
        self.id = id
    }
}

#[derive(Default)]
pub struct Library {
    id_counter: u32,
    state: ListState,
    tracks: Vec<Track>,
    active_track: Arc<Mutex<Option<String>>>,
}

impl Library {
    pub fn new(active_track: Arc<Mutex<Option<String>>>) -> Self {
        Self {
            id_counter: 0,
            state: ListState::default(),
            tracks: vec![],
            active_track,
        }
    }

    pub fn add_dir(&mut self, dir: &String) -> Result<(), io::Error> {
        for entry in fs::read_dir(dir)? {
            let path = entry?.path();
            let ext = path.extension().unwrap();
            if path.is_file() && SUPPORTED_EXTENSIONS.contains(&ext.to_str().unwrap()) {
                self.add(&path);
            }
        }
        Ok(())
    }

    fn next_id(&mut self) -> u32 {
        let next_id = self.id_counter;
        self.id_counter += 1;
        next_id
    }

    fn add(&mut self, path: &Path) {
        let mut track = Track::from_mp3(path);
        track.set_id(self.next_id());
        self.tracks.push(track);
    }

    pub fn select_next(&mut self) {
        self.state.select_next();
    }

    pub fn select_prev(&mut self) {
        self.state.select_previous();
    }

    pub fn change_track(&mut self) {
        if let Some(i) = self.state.selected() {
            let mut track = self.active_track.lock().expect("error unlocking mutex");
            *track = Some(
                self.tracks
                    .get(i)
                    .expect("error indexing tracks")
                    .path
                    .clone(),
            );
        }
    }

    pub fn render(&mut self, area: Rect, buf: &mut Buffer) {
        let block = Block::new().title(Line::raw("library").centered());

        let tracks: Vec<ListItem> = self
            .tracks
            .iter()
            .enumerate()
            .map(|(i, track)| ListItem::from(format!("{i}. {}", track.title)))
            .collect();

        let list = List::new(tracks)
            .block(block)
            .highlight_style(SELECTED_STYLE)
            .highlight_symbol("> ");

        StatefulWidget::render(list, area, buf, &mut self.state);
    }
}
