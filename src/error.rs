use crate::decode;
use crate::engine;
use crate::playback;

#[derive(Debug)]
pub enum PlayerError {
    MissingArgument,
    Decode(decode::DecodeError),
    Engine(engine::EngineError),
    Playback(playback::PlaybackError),
    Io(std::io::Error),
}

impl From<decode::DecodeError> for PlayerError {
    fn from(err: decode::DecodeError) -> Self {
        Self::Decode(err)
    }
}

impl From<playback::PlaybackError> for PlayerError {
    fn from(err: playback::PlaybackError) -> Self {
        Self::Playback(err)
    }
}

impl From<std::io::Error> for PlayerError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err)
    }
}
