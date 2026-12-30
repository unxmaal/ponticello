#[derive(Debug, Clone, PartialEq)]
pub struct RawTrack {
    pub pid: String,
    pub name: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub track: u32,
    pub disc: u32,
    pub seconds: f64,
    pub size: u64,
    pub kind: String,
    pub class: String,
    pub location: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RawPlaylist {
    pub pid: String,
    pub name: String,
    pub tracks: Vec<RawTrack>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum LibraryError {
    NotAllowed,
    NotRunning,
    Timeout,
    PlaylistMissing(String),
    Failed(String),
}

pub trait Library: Send + Sync {
    fn list(&self) -> Result<Vec<(String, String)>, LibraryError>;
    fn playlist(&self, pid: &str) -> Result<RawPlaylist, LibraryError>;
}
