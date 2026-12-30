use ponticello_bridge::library::{Library, LibraryError, RawPlaylist};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct State {
    playlists: Vec<RawPlaylist>,
    fail: Option<LibraryError>,
    calls: usize,
}

#[derive(Clone)]
pub struct FakeLibrary {
    state: Arc<Mutex<State>>,
}

impl FakeLibrary {
    pub fn new(playlists: Vec<RawPlaylist>) -> FakeLibrary {
        FakeLibrary {
            state: Arc::new(Mutex::new(State {
                playlists,
                ..State::default()
            })),
        }
    }

    fn with<T>(&self, f: impl FnOnce(&mut State) -> T) -> T {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut guard)
    }

    pub fn set(&self, playlists: Vec<RawPlaylist>) {
        self.with(|s| s.playlists = playlists);
    }

    pub fn fail_with(&self, error: LibraryError) {
        self.with(|s| s.fail = Some(error));
    }

    pub fn heal(&self) {
        self.with(|s| s.fail = None);
    }

    pub fn calls(&self) -> usize {
        self.with(|s| s.calls)
    }
}

impl Library for FakeLibrary {
    fn list(&self) -> Result<Vec<(String, String)>, LibraryError> {
        self.with(|s| {
            if let Some(e) = &s.fail {
                return Err(e.clone());
            }
            Ok(s.playlists
                .iter()
                .map(|p| (p.pid.clone(), p.name.clone()))
                .collect())
        })
    }

    fn playlist(&self, pid: &str) -> Result<RawPlaylist, LibraryError> {
        self.with(|s| {
            s.calls += 1;
            if let Some(e) = &s.fail {
                return Err(e.clone());
            }
            s.playlists
                .iter()
                .find(|p| p.pid == pid)
                .cloned()
                .ok_or_else(|| LibraryError::PlaylistMissing(pid.to_string()))
        })
    }
}
