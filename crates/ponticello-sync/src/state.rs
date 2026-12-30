use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use rusqlite::config::DbConfig;
use rusqlite::{params, Connection, OptionalExtension, Row, Transaction};
use serde::{Deserialize, Serialize};

use crate::files::cut;
use crate::model::{HavePlaylist, HaveTrack, Health, SyncError, TrackInfo};

const VERSION: i64 = 1;

const SCHEMA: &str = "
    CREATE TABLE meta(key PRIMARY KEY, value);
    CREATE TABLE tracks(id PRIMARY KEY, rel_path UNIQUE, rev, size, fingerprint,
        title, artist, seconds);
    CREATE TABLE playlists(id PRIMARY KEY, rel_path UNIQUE, hash);
    CREATE TABLE intents(n INTEGER PRIMARY KEY, body);
";

// Selecting every column proves at open that the tables are there and whole.
const TRACKS: &str =
    "SELECT id, rel_path, rev, size, fingerprint, title, artist, seconds FROM tracks";
const PLAYLISTS: &str = "SELECT id, rel_path, hash FROM playlists";
const INTENTS: &str = "SELECT n, body FROM intents";
const PAST: &str = "SELECT rel_path, id FROM past";
// Not in SCHEMA: files of an older version get it at open, and keep their user_version.
const PAST_TABLE: &str = "CREATE TABLE IF NOT EXISTS past(rel_path PRIMARY KEY, id)";
const PUT_PLAYLIST: &str = "INSERT INTO playlists(id, rel_path, hash) VALUES (?1, ?2, ?3)
    ON CONFLICT(id) DO UPDATE SET rel_path = ?2, hash = ?3";

fn failed(error: impl std::fmt::Display) -> SyncError {
    SyncError::State(error.to_string())
}

fn create(db: &mut Connection, instance: &str) -> rusqlite::Result<()> {
    cut!("state.create.before");
    let tx = db.transaction()?;
    tx.execute_batch(SCHEMA)?;
    tx.execute(
        "INSERT INTO meta(key, value) VALUES ('instance', ?1)",
        [instance],
    )?;
    tx.pragma_update(None, "user_version", VERSION)?;
    cut!("state.create.uncommitted");
    tx.commit()?;
    cut!("state.create.after");
    Ok(())
}

fn track(row: &Row) -> rusqlite::Result<(String, HaveTrack)> {
    let have = HaveTrack {
        rel_path: row.get(1)?,
        rev: row.get(2)?,
        size: row.get(3)?,
        fingerprint: row.get(4)?,
        title: row.get(5)?,
        artist: row.get(6)?,
        seconds: row.get(7)?,
        health: Health::Good,
    };
    Ok((row.get(0)?, have))
}

fn playlist(row: &Row) -> rusqlite::Result<(String, HavePlaylist)> {
    let have = HavePlaylist {
        rel_path: row.get(1)?,
        hash: row.get(2)?,
    };
    Ok((row.get(0)?, have))
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[allow(clippy::large_enum_variant)] // the shape is the contract's
pub enum Intent {
    Commit {
        track: TrackInfo,
        rel_path: String,
        fingerprint: String,
        replaces: Option<String>,
    },
    Remove {
        id: String,
        rel_path: String,
    },
    WritePlaylist {
        id: String,
        rel_path: String,
        hash: String,
    },
}

fn decode(body: &str) -> Result<Intent, SyncError> {
    serde_json::from_str(body).map_err(failed)
}

// Records where the track was, unless it stays there.
fn leave(tx: &Transaction, id: &str, next: Option<&str>) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT OR REPLACE INTO past(rel_path, id)
         SELECT rel_path, id FROM tracks WHERE id = ?1 AND rel_path IS NOT ?2",
        params![id, next],
    )?;
    Ok(())
}

fn forget(tx: &Transaction, id: &str) -> rusqlite::Result<()> {
    leave(tx, id, None)?;
    tx.execute("DELETE FROM tracks WHERE id = ?1", [id])?;
    Ok(())
}

fn apply(tx: &Transaction, intent: Intent) -> rusqlite::Result<()> {
    match intent {
        // A conflict on rel_path fails: another track's row is never replaced.
        Intent::Commit {
            track,
            rel_path,
            fingerprint,
            replaces: _,
        } => {
            leave(tx, &track.id, Some(&rel_path))?;
            tx.execute(
                "INSERT INTO tracks(id, rel_path, rev, size, fingerprint, title, artist, seconds)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(id) DO UPDATE SET rel_path = ?2, rev = ?3, size = ?4,
                 fingerprint = ?5, title = ?6, artist = ?7, seconds = ?8",
                params![
                    track.id,
                    rel_path,
                    track.rev,
                    track.size,
                    fingerprint,
                    track.title,
                    track.artist,
                    track.seconds
                ],
            )?;
        }
        Intent::Remove { id, rel_path: _ } => forget(tx, &id)?,
        Intent::WritePlaylist { id, rel_path, hash } => {
            tx.execute(PUT_PLAYLIST, [id, rel_path, hash])?;
        }
    }
    Ok(())
}

pub struct State {
    db: Connection,
}

impl State {
    pub fn open(path: &Path, instance: &str) -> Result<State, SyncError> {
        let mut db = Connection::open(path).map_err(failed)?;
        // A refused file must not be rewritten when it is closed.
        db.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)
            .map_err(failed)?;
        // Reading first rolls back a creation that a power cut broke off.
        let version: i64 = db
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .map_err(failed)?;
        let new = fs::metadata(path).map_err(failed)?.len() == 0;
        if !new {
            if version != VERSION {
                return Err(SyncError::State(format!("schema version {version}")));
            }
            for query in [TRACKS, PLAYLISTS, INTENTS] {
                db.prepare(query).map_err(failed)?;
            }
            let owner: String = db
                .query_row("SELECT value FROM meta WHERE key = 'instance'", [], |row| {
                    row.get(0)
                })
                .map_err(failed)?;
            if owner != instance {
                return Err(SyncError::WrongSource);
            }
        }
        db.pragma_update(None, "journal_mode", "DELETE")
            .map_err(failed)?;
        db.pragma_update(None, "synchronous", "FULL")
            .map_err(failed)?;
        if new {
            create(&mut db, instance).map_err(failed)?;
        }
        db.execute_batch(PAST_TABLE).map_err(failed)?;
        db.prepare(PAST).map_err(failed)?;
        Ok(State { db })
    }

    fn rows<C: FromIterator<T>, T>(
        &self,
        query: &str,
        read: fn(&Row) -> rusqlite::Result<T>,
    ) -> Result<C, SyncError> {
        let mut statement = self.db.prepare(query).map_err(failed)?;
        let rows = statement.query_map([], read).map_err(failed)?;
        rows.collect::<rusqlite::Result<C>>().map_err(failed)
    }

    pub fn tracks(&self) -> Result<BTreeMap<String, HaveTrack>, SyncError> {
        self.rows(TRACKS, track)
    }

    pub fn playlists(&self) -> Result<BTreeMap<String, HavePlaylist>, SyncError> {
        self.rows(PLAYLISTS, playlist)
    }

    fn run(&mut self, sql: &str, params: impl rusqlite::Params) -> Result<(), SyncError> {
        self.db.execute(sql, params).map_err(failed)?;
        Ok(())
    }

    /// Path to track ID, of songs that are no longer there.
    pub fn past(&self) -> Result<BTreeMap<String, String>, SyncError> {
        self.rows(PAST, |row| Ok((row.get(0)?, row.get(1)?)))
    }

    pub fn put_playlist(&mut self, id: &str, p: &HavePlaylist) -> Result<(), SyncError> {
        cut!("state.put_playlist.before");
        self.run(PUT_PLAYLIST, [id, &p.rel_path, &p.hash])?;
        cut!("state.put_playlist.after");
        Ok(())
    }

    pub fn drop_playlist(&mut self, id: &str) -> Result<(), SyncError> {
        cut!("state.drop_playlist.before");
        self.run("DELETE FROM playlists WHERE id = ?1", [id])?;
        cut!("state.drop_playlist.after");
        Ok(())
    }

    pub fn forget(&mut self, id: &str) -> Result<(), SyncError> {
        cut!("state.forget.before");
        let tx = self.db.transaction().map_err(failed)?;
        forget(&tx, id).map_err(failed)?;
        tx.commit().map_err(failed)?;
        cut!("state.forget.after");
        Ok(())
    }

    pub fn begin(&mut self, intent: &Intent) -> Result<i64, SyncError> {
        let body = serde_json::to_string(intent).map_err(failed)?;
        cut!("state.begin.before");
        self.run("INSERT INTO intents(body) VALUES (?1)", [body])?;
        cut!("state.begin.after");
        Ok(self.db.last_insert_rowid())
    }

    pub fn finish(&mut self, intent: i64) -> Result<(), SyncError> {
        cut!("state.finish.before");
        let tx = self.db.transaction().map_err(failed)?;
        let body: Option<String> = tx
            .query_row("SELECT body FROM intents WHERE n = ?1", [intent], |row| {
                row.get(0)
            })
            .optional()
            .map_err(failed)?;
        let Some(body) = body else {
            return Err(SyncError::State(format!("no intent {intent}")));
        };
        apply(&tx, decode(&body)?).map_err(failed)?;
        tx.execute("DELETE FROM intents WHERE n = ?1", [intent])
            .map_err(failed)?;
        cut!("state.finish.uncommitted");
        tx.commit().map_err(failed)?;
        cut!("state.finish.after");
        Ok(())
    }

    pub fn abandon(&mut self, intent: i64) -> Result<(), SyncError> {
        cut!("state.abandon.before");
        self.run("DELETE FROM intents WHERE n = ?1", [intent])?;
        cut!("state.abandon.after");
        Ok(())
    }

    /// Songs found on the card, in one step: nothing was moved, so no intent is needed.
    pub fn adopt(&mut self, songs: &[(&TrackInfo, &str, String)]) -> Result<(), SyncError> {
        cut!("state.adopt.before");
        let tx = self.db.transaction().map_err(failed)?;
        for (track, rel_path, fingerprint) in songs {
            let song = Intent::Commit {
                track: (*track).clone(),
                rel_path: (*rel_path).to_owned(),
                fingerprint: fingerprint.clone(),
                replaces: None,
            };
            apply(&tx, song).map_err(failed)?;
        }
        tx.commit().map_err(failed)?;
        cut!("state.adopt.after");
        Ok(())
    }

    pub fn intents(&self) -> Result<Vec<(i64, Intent)>, SyncError> {
        let query = format!("{INTENTS} ORDER BY n");
        let rows: Vec<(i64, String)> = self.rows(&query, |row| Ok((row.get(0)?, row.get(1)?)))?;
        rows.into_iter()
            .map(|(n, body)| Ok((n, decode(&body)?)))
            .collect()
    }
}
