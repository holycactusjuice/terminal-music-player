#[repr(u8)]
#[derive(PartialEq, Eq)]
pub enum PlaybackState {
    Idle = 0,
    Playing = 1,
    Paused = 2,
    Quit = 3,
    Unknown = u8::MAX,
}

impl PlaybackState {
    pub fn from(v: u8) -> Self {
        match v {
            0 => Self::Idle,
            1 => Self::Playing,
            2 => Self::Paused,
            3 => Self::Quit,
            _ => Self::Unknown,
        }
    }
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Playing => "playing",
            Self::Paused => "paused",
            Self::Quit => "quit",
            Self::Unknown => "unknown",
        }
    }
}
