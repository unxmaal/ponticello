use crate::snapshot::Snapshot;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

pub fn save(path: &Path, snapshot: &Snapshot) -> std::io::Result<()> {
    let bytes = serde_json::to_vec(snapshot)?;
    let part = path.with_extension("part");
    // A leftover from a broken save may not be private, so it is not reused.
    match fs::remove_file(&part) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&part)?;
    file.write_all(&bytes)?;
    file.sync_all()?;
    fs::rename(&part, path)
}

pub fn load(path: &Path, instance: &str) -> Option<Snapshot> {
    let snapshot: Snapshot = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    // A playlist may parse without its songs; the count shows that they were lost.
    let whole = snapshot
        .playlists
        .iter()
        .all(|list| list.entry.len() == list.info.song_count as usize);
    (whole && snapshot.instance == instance).then_some(snapshot)
}
