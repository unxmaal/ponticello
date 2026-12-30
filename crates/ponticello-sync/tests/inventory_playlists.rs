use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use ponticello_sync::inventory::take;
use ponticello_sync::model::{HavePlaylist, SyncError, Wanted, WantedPlaylist};
use ponticello_sync::plan::plan;
use ponticello_sync::state::State;

const LIST: &str = "Playlists/x.m3u8";

// a card with one recorded playlist, and its file when `text` is given
fn card(dir: &Path, text: Option<&[u8]>) -> State {
    fs::create_dir_all(dir.join("card/Playlists")).unwrap();
    if let Some(bytes) = text {
        fs::write(dir.join("card").join(LIST), bytes).unwrap();
    }
    let mut state = State::open(&dir.join("state.db"), "0123abcd").unwrap();
    let playlist = HavePlaylist {
        rel_path: LIST.into(),
        hash: "one".into(),
    };
    state.put_playlist("pl-x", &playlist).unwrap();
    state
}

fn wanted() -> Wanted {
    Wanted {
        generation: "g".into(),
        stale: false,
        unapplied: 0,
        playlists: vec![WantedPlaylist {
            id: "pl-x".into(),
            name: "x".into(),
            entries: Vec::new(),
        }],
    }
}

#[test]
fn a_deleted_playlist_file_comes_again() {
    let dir = tempfile::tempdir().unwrap();
    let state = card(dir.path(), None);
    let have = take(&dir.path().join("card"), &state).unwrap();
    assert_eq!(have.playlists["pl-x"].hash, "");
    let writes = plan(&wanted(), &have).playlists;
    assert_eq!(writes.len(), 1);
    assert_eq!(writes[0].rel_path, LIST);
}

#[test]
fn a_present_one_keeps_its_hash() {
    let dir = tempfile::tempdir().unwrap();
    let state = card(dir.path(), Some(b"edited by hand"));
    let have = take(&dir.path().join("card"), &state).unwrap();
    assert_eq!(have.playlists["pl-x"].hash, "one");
}

#[test]
fn the_state_is_not_changed() {
    let dir = tempfile::tempdir().unwrap();
    let state = card(dir.path(), None);
    take(&dir.path().join("card"), &state).unwrap();
    assert_eq!(state.playlists().unwrap()["pl-x"].hash, "one");
}

#[test]
fn an_unreadable_folder_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let state = card(dir.path(), Some(b"list"));
    let folder = dir.path().join("card/Playlists");
    fs::set_permissions(&folder, Permissions::from_mode(0o000)).unwrap();
    let got = matches!(
        take(&dir.path().join("card"), &state),
        Err(SyncError::Storage(_))
    );
    fs::set_permissions(&folder, Permissions::from_mode(0o755)).unwrap();
    assert!(got);
}
