use std::{
    fs, io,
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};

use lofty::{
    error::FileParseError,
    file::{AudioFile, TaggedFileExt},
    read_from_path,
    tag::Accessor,
};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style, palette::material::LIGHT_GREEN},
    text::{Line, Span},
    widgets::{Block, HighlightSpacing, List, ListItem, ListState, StatefulWidget},
};

const SUPPORTED_EXTENSIONS: &[&str] = &["mp3", "wav"];
const SELECTED_STYLE: Style = Style::new()
    .bg(LIGHT_GREEN.c50)
    .add_modifier(Modifier::BOLD);
const HIGHLIGHT_SYMBOL: &str = "> ";

#[derive(Debug, Clone)]
pub struct Track {
    id: u32,
    path: String,
    pub title: String,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub duration: Duration,
}

impl Track {
    pub fn empty() -> Self {
        Self {
            id: 0,
            path: String::from(""),
            title: String::from(""),
            artist: None,
            album: None,
            duration: Duration::from_secs(0),
        }
    }

    pub fn from_mp3(path: &Path) -> Result<Self, FileParseError> {
        let path = path.to_str().unwrap().to_string();

        let tagged = read_from_path(&path)?;
        let tag = tagged.primary_tag().or_else(|| tagged.first_tag());

        let title = tag
            .and_then(|t| t.title())
            .map(String::from)
            .unwrap_or_else(|| Track::title_from_path(&path));
        let artist = tag.and_then(|t| t.artist()).map(String::from);
        let album = tag.and_then(|t| t.album()).map(String::from);
        let duration = tagged.properties().duration();

        Ok(Self {
            id: 0,
            path,
            title,
            artist,
            album,
            duration,
        })
    }

    fn title_from_path(path: &str) -> String {
        path.split("/")
            .last()
            .unwrap()
            .split(".")
            .next()
            .unwrap()
            .to_string()
    }

    pub fn set_id(&mut self, id: u32) {
        self.id = id
    }

    pub fn path(&self) -> String {
        self.path.clone()
    }
}

#[derive(Default)]
pub struct Library {
    id_counter: u32,
    state: ListState,
    tracks: Vec<Track>,
    active_track: Arc<Mutex<Option<Track>>>,
}

impl Library {
    pub fn new(active_track: Arc<Mutex<Option<Track>>>) -> Self {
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
            let ext = match path.extension() {
                Some(ext) => ext,
                None => continue,
            };
            if path.is_file() && SUPPORTED_EXTENSIONS.contains(&ext.to_str().unwrap()) {
                let _ = self.add(&path);
            }
        }
        Ok(())
    }

    fn next_id(&mut self) -> u32 {
        let next_id = self.id_counter;
        self.id_counter += 1;
        next_id
    }

    fn add(&mut self, path: &Path) -> Result<(), FileParseError> {
        let mut track = Track::from_mp3(path)?;
        track.set_id(self.next_id());
        self.tracks.push(track);
        Ok(())
    }

    pub fn select_next(&mut self) {
        self.state.select_next();
    }

    pub fn select_prev(&mut self) {
        self.state.select_previous();
    }

    pub fn deselect(&mut self) {
        self.state = ListState::default();
        self.update_active_track();
    }

    pub fn update_active_track(&mut self) {
        let mut track = self.active_track.lock().expect("error unlocking mutex");
        *track = match self.state.selected() {
            Some(i) => Some(self.tracks.get(i).expect("error indexing tracks").clone()),
            None => None,
        }
    }

    pub fn render(&mut self, area: Rect, buf: &mut Buffer) {
        let block = Block::new().title(Line::raw("your songs").centered());
        let width = area.width;

        let tracks: Vec<ListItem> = self
            .tracks
            .iter()
            .map(|track| {
                let artist = match &track.artist {
                    Some(artist) => artist.clone(),
                    None => String::from("?"),
                };
                let title_span = Span::raw(track.title.clone());
                let artist_span = Span::raw(artist);
                let pad = width.saturating_sub((title_span.width() + artist_span.width()) as u16);
                let line = Line::from(vec![
                    title_span,
                    Span::raw(" ".repeat((pad - HIGHLIGHT_SYMBOL.len() as u16 * 2).into())),
                    artist_span,
                ]);
                ListItem::from(line)
            })
            .collect();

        let list = List::new(tracks)
            .block(block)
            .highlight_style(SELECTED_STYLE)
            .highlight_symbol(HIGHLIGHT_SYMBOL)
            .highlight_spacing(HighlightSpacing::Always);

        StatefulWidget::render(list, area, buf, &mut self.state);
    }
}
