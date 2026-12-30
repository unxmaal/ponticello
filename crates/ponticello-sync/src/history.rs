use std::fs;
use std::path::Path;
use std::time::Duration;

use ponticello_proto::listen::Listen;
use rusqlite::config::DbConfig;
use rusqlite::{Connection, Params, Transaction, TransactionBehavior};

use crate::model::SyncError;

const VERSION: i64 = 1;

const SCHEMA: &str =
    "CREATE TABLE listens(id TEXT PRIMARY KEY, started INTEGER, sent INTEGER, body TEXT);
     CREATE TABLE undated(id TEXT PRIMARY KEY, boot TEXT, started_ms INTEGER, ended_ms INTEGER,
                          body TEXT)";
const ALL: &str = "SELECT body FROM listens ORDER BY started, rowid";
const UNSENT: &str = "SELECT body FROM listens WHERE sent = 0 ORDER BY started, rowid LIMIT ?1";
const WAITING: &str = "SELECT boot, started_ms, ended_ms, body FROM undated ORDER BY rowid";
const INSERT: &str = "INSERT INTO listens(id, started, sent, body) VALUES (?1, ?2, 0, ?3)
                      ON CONFLICT(id) DO NOTHING";

fn failed(error: impl std::fmt::Display) -> SyncError {
    SyncError::State(error.to_string())
}

fn version(db: &Connection) -> Result<i64, SyncError> {
    db.query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(failed)
}

fn empty(path: &Path) -> Result<bool, SyncError> {
    Ok(fs::metadata(path).map_err(failed)?.len() == 0)
}

fn millis(ms: u64) -> i64 {
    i64::try_from(ms).unwrap_or(i64::MAX)
}

fn insert(db: &Connection, listen: &Listen) -> Result<usize, SyncError> {
    let body = serde_json::to_string(listen).map_err(failed)?;
    db.execute(INSERT, (&listen.id, listen.started, body))
        .map_err(failed)
}

// The length is read again under the write lock: the player and a sync may both be first.
fn create(db: &Connection, path: &Path) -> Result<(), SyncError> {
    let tx = Transaction::new_unchecked(db, TransactionBehavior::Immediate).map_err(failed)?;
    if empty(path)? {
        tx.execute_batch(SCHEMA).map_err(failed)?;
        tx.pragma_update(None, "user_version", VERSION)
            .map_err(failed)?;
    }
    tx.commit().map_err(failed)
}

pub struct History {
    db: Connection,
}

impl History {
    pub fn open(path: &Path) -> Result<History, SyncError> {
        let db = Connection::open(path).map_err(failed)?;
        db.busy_timeout(Duration::from_secs(2)).map_err(failed)?;
        // A refused file must not be rewritten when it is closed.
        db.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)
            .map_err(failed)?;
        // Reading first rolls back a creation that a power cut broke off.
        version(&db)?;
        db.pragma_update(None, "synchronous", "FULL")
            .map_err(failed)?;
        if empty(path)? {
            create(&db, path)?;
        }
        let found = version(&db)?;
        if found != VERSION {
            return Err(SyncError::State(format!("schema version {found}")));
        }
        db.prepare(ALL).map_err(failed)?;
        db.prepare(UNSENT).map_err(failed)?;
        db.prepare(WAITING).map_err(failed)?;
        Ok(History { db })
    }

    pub fn add(&mut self, listen: &Listen) -> Result<(), SyncError> {
        insert(&self.db, listen)?;
        Ok(())
    }

    pub fn unsent(&self, limit: usize) -> Result<Vec<Listen>, SyncError> {
        self.listens(UNSENT, [i64::try_from(limit).unwrap_or(i64::MAX)])
    }

    pub fn mark_sent(&mut self, ids: &[String]) -> Result<(), SyncError> {
        let tx = self.db.transaction().map_err(failed)?;
        for id in ids {
            tx.execute("UPDATE listens SET sent = 1 WHERE id = ?1", [id])
                .map_err(failed)?;
        }
        tx.commit().map_err(failed)
    }

    pub fn all(&self) -> Result<Vec<Listen>, SyncError> {
        self.listens(ALL, [])
    }

    fn listens(&self, query: &str, params: impl Params) -> Result<Vec<Listen>, SyncError> {
        let mut statement = self.db.prepare(query).map_err(failed)?;
        let bodies = statement
            .query_map(params, |row| row.get::<_, String>(0))
            .map_err(failed)?;
        bodies
            .map(|body| serde_json::from_str(&body.map_err(failed)?).map_err(failed))
            .collect()
    }

    pub fn add_undated(
        &mut self,
        listen: &Listen,
        boot: &str,
        started_ms: u64,
        ended_ms: u64,
    ) -> Result<(), SyncError> {
        let body = serde_json::to_string(listen).map_err(failed)?;
        self.db
            .execute(
                "INSERT INTO undated(id, boot, started_ms, ended_ms, body)
                 SELECT ?1, ?2, ?3, ?4, ?5 WHERE NOT EXISTS (SELECT 1 FROM listens WHERE id = ?1)
                 ON CONFLICT(id) DO NOTHING",
                (&listen.id, boot, millis(started_ms), millis(ended_ms), body),
            )
            .map_err(failed)?;
        Ok(())
    }

    pub fn undated(&self) -> Result<usize, SyncError> {
        let count: i64 = self
            .db
            .query_row("SELECT count(*) FROM undated", [], |row| row.get(0))
            .map_err(failed)?;
        usize::try_from(count).map_err(failed)
    }

    pub fn date(&mut self, boot: &str, now_ms: u64, now: i64) -> Result<usize, SyncError> {
        let now_ms = millis(now_ms);
        let at = |ms: i64| now.saturating_sub(now_ms.saturating_sub(ms).max(0) / 1000);
        // Immediate: a second caller waits here and then finds nothing.
        let tx =
            Transaction::new_unchecked(&self.db, TransactionBehavior::Immediate).map_err(failed)?;
        let mut dated = 0;
        {
            let mut waiting = tx.prepare(WAITING).map_err(failed)?;
            let mut rows = waiting.query([]).map_err(failed)?;
            while let Some(row) = rows.next().map_err(failed)? {
                let body: String = row.get(3).map_err(failed)?;
                let mut listen: Listen = serde_json::from_str(&body).map_err(failed)?;
                if row.get::<_, String>(0).map_err(failed)? == boot {
                    listen.started = at(row.get(1).map_err(failed)?);
                    listen.ended = at(row.get(2).map_err(failed)?);
                } else {
                    listen.started = at(0);
                    listen.ended = at(0);
                }
                dated += insert(&tx, &listen)?;
            }
        }
        tx.execute("DELETE FROM undated", []).map_err(failed)?;
        tx.commit().map_err(failed)?;
        Ok(dated)
    }
}
