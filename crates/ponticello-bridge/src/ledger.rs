use std::ffi::OsString;
use std::fmt::Display;
use std::fs::{self, File, OpenOptions, Permissions};
use std::io::{self, Read};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use ponticello_proto::ids::{parse_id, IdKind};
use ponticello_proto::listen::{Listen, Receipt};
use ponticello_proto::stars::Wish;
use rusqlite::{Connection, OpenFlags, OptionalExtension, Transaction, TransactionBehavior};

use crate::changes::Step;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mark {
    Done,
    Nothing,
    Gone,
    Doubt,
}

impl Mark {
    const ALL: [Mark; 4] = [Mark::Done, Mark::Nothing, Mark::Gone, Mark::Doubt];

    fn name(self) -> &'static str {
        match self {
            Mark::Done => "done",
            Mark::Nothing => "nothing",
            Mark::Gone => "gone",
            Mark::Doubt => "doubt",
        }
    }
}

const APPLICATION_ID: i32 = i32::from_be_bytes(*b"PONL");
const VERSION: i32 = 1;

pub struct Ledger {
    db: Mutex<Connection>,
    instance: String,
}

impl Ledger {
    pub fn open(path: &Path, instance: &str) -> Result<Ledger, String> {
        if !path.try_exists().map_err(text)? {
            create(path, instance)?;
        }
        // The header is read first so that SQLite never touches a file that is not ours.
        check_header(path)?;
        let db = connect(path)?;
        let check: String = db
            .query_row("PRAGMA integrity_check", [], |row| row.get(0))
            .map_err(text)?;
        // SQLite reads a cut last page as zeros and finds nothing wrong.
        let size: u64 = db
            .query_row(
                "SELECT page_count * page_size FROM pragma_page_count(), pragma_page_size()",
                [],
                |row| row.get(0),
            )
            .map_err(text)?;
        if fs::metadata(path).map_err(text)?.len() < size {
            return Err("not a good ledger: it is cut short".to_string());
        }
        let version: i32 = db
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .map_err(text)?;
        if check != "ok" || version != VERSION {
            return Err(format!("not a good ledger: {check}, version {version}"));
        }
        db.prepare("SELECT id, body, mark, step FROM listens")
            .map_err(text)?;
        db.prepare("SELECT n, body, open FROM steps")
            .map_err(text)?;
        let owner: String = db
            .query_row("SELECT instance FROM meta", [], |row| row.get(0))
            .map_err(text)?;
        if owner != instance {
            return Err(format!("the ledger belongs to instance {owner}"));
        }
        fs::set_permissions(path, Permissions::from_mode(0o600)).map_err(text)?;
        let ledger = Ledger {
            db: Mutex::new(db),
            instance: instance.to_string(),
        };
        // Added after version 1, so an older ledger gets them here.
        ledger.write(|tx| {
            tx.execute_batch(
                "CREATE TABLE IF NOT EXISTS waiting
                     (track TEXT PRIMARY KEY, before INTEGER NOT NULL, rating INTEGER NOT NULL);
                 CREATE TABLE IF NOT EXISTS star_log
                     (n INTEGER PRIMARY KEY, at INTEGER NOT NULL, track TEXT NOT NULL,
                      before INTEGER NOT NULL, rating INTEGER NOT NULL);",
            )
            .map_err(text)
        })?;
        Ok(ledger)
    }

    pub fn add(&self, listens: &[Listen]) -> Result<Receipt, String> {
        let mut receipt = Receipt {
            stored: Vec::new(),
            refused: Vec::new(),
        };
        self.write(|tx| {
            for listen in listens {
                let good_id = listen.id.len() == 32
                    && listen
                        .id
                        .bytes()
                        .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
                if !good_id || parse_id(IdKind::Track, &self.instance, &listen.track).is_none() {
                    receipt.refused.push(listen.id.clone());
                    continue;
                }
                let body = serde_json::to_string(listen).map_err(text)?;
                // The first copy wins, whatever state it is in by now.
                tx.execute(
                    "INSERT INTO listens (id, body) VALUES (?1, ?2) ON CONFLICT (id) DO NOTHING",
                    (&listen.id, body),
                )
                .map_err(text)?;
                receipt.stored.push(listen.id.clone());
            }
            Ok(())
        })?;
        Ok(receipt)
    }

    pub fn pending(&self) -> Result<Vec<Listen>, String> {
        let db = self.lock();
        let mut query = db
            .prepare("SELECT body FROM listens WHERE mark IS NULL AND step IS NULL ORDER BY rowid")
            .map_err(text)?;
        let rows = query
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(text)?;
        rows.map(|body| serde_json::from_str(&body.map_err(text)?).map_err(text))
            .collect()
    }

    pub fn mark(&self, ids: &[String], mark: Mark) -> Result<(), String> {
        self.write(|tx| {
            for id in ids {
                let (old, step): (Option<String>, Option<i64>) = tx
                    .query_row(
                        "SELECT mark, step FROM listens WHERE id = ?1",
                        [id],
                        |row| Ok((row.get(0)?, row.get(1)?)),
                    )
                    .map_err(|e| format!("listen {id}: {e}"))?;
                match old {
                    Some(old) if old == mark.name() => {}
                    Some(old) => return Err(format!("listen {id} is already marked {old}")),
                    None if step.is_some() => {
                        return Err(format!("listen {id} is in an open step"))
                    }
                    None => {
                        tx.execute(
                            "UPDATE listens SET mark = ?1 WHERE id = ?2",
                            (mark.name(), id),
                        )
                        .map_err(text)?;
                    }
                }
            }
            Ok(())
        })
    }

    pub fn begin(&self, step: &Step) -> Result<i64, String> {
        if step.listens.is_empty() {
            return Err("a step with no listens".to_string());
        }
        self.write(|tx| {
            // Two open steps on one count would both be judged Done after a single write.
            if open_steps(tx)?
                .iter()
                .any(|(_, open)| open.pid == step.pid && open.kind == step.kind)
            {
                return Err(format!("track {} already has an open step", step.pid));
            }
            let body = serde_json::to_string(step).map_err(text)?;
            tx.execute("INSERT INTO steps (body, open) VALUES (?1, 1)", [body])
                .map_err(text)?;
            let n = tx.last_insert_rowid();
            for id in &step.listens {
                let taken = tx
                    .execute(
                        "UPDATE listens SET step = ?1
                         WHERE id = ?2 AND mark IS NULL AND step IS NULL",
                        (n, id),
                    )
                    .map_err(text)?;
                if taken != 1 {
                    return Err(format!("listen {id} is not pending"));
                }
            }
            Ok(n)
        })
    }

    pub fn steps(&self) -> Result<Vec<(i64, Step)>, String> {
        open_steps(&self.lock())
    }

    pub fn finish(&self, n: i64, mark: Mark) -> Result<(), String> {
        self.write(|tx| {
            close(tx, n)?;
            tx.execute(
                "UPDATE listens SET mark = ?1 WHERE step = ?2",
                (mark.name(), n),
            )
            .map_err(text)?;
            Ok(())
        })
    }

    pub fn abandon(&self, n: i64) -> Result<(), String> {
        self.write(|tx| {
            close(tx, n)?;
            tx.execute("UPDATE listens SET step = NULL WHERE step = ?1", [n])
                .map_err(text)?;
            Ok(())
        })
    }

    pub fn mark_of(&self, id: &str) -> Result<Option<Mark>, String> {
        let name: Option<Option<String>> = self
            .lock()
            .query_row("SELECT mark FROM listens WHERE id = ?1", [id], |row| {
                row.get(0)
            })
            .optional()
            .map_err(text)?;
        let Some(name) = name.flatten() else {
            return Ok(None);
        };
        match Mark::ALL.into_iter().find(|mark| mark.name() == name) {
            Some(mark) => Ok(Some(mark)),
            None => Err(format!("unknown mark {name}")),
        }
    }

    pub fn tally(&self) -> Result<(u32, u32), String> {
        self.lock()
            .query_row(
                "SELECT count(*) FILTER (WHERE mark IS NULL),
                        count(*) FILTER (WHERE mark = ?1)
                 FROM listens",
                [Mark::Doubt.name()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .map_err(text)
    }

    pub fn keep_waiting(&self, wishes: &[Wish]) -> Result<(), String> {
        self.write(|tx| {
            tx.execute("DELETE FROM waiting", []).map_err(text)?;
            for wish in wishes {
                tx.execute(
                    "INSERT INTO waiting (track, before, rating) VALUES (?1, ?2, ?3)",
                    (&wish.track, wish.before, wish.rating),
                )
                .map_err(text)?;
            }
            Ok(())
        })
    }

    pub fn waiting_stars(&self) -> Result<Vec<Wish>, String> {
        let db = self.lock();
        let mut query = db
            .prepare("SELECT track, before, rating FROM waiting ORDER BY track")
            .map_err(text)?;
        let rows = query
            .query_map([], |row| {
                Ok(Wish {
                    track: row.get(0)?,
                    before: row.get(1)?,
                    rating: row.get(2)?,
                })
            })
            .map_err(text)?;
        rows.map(|row| row.map_err(text)).collect()
    }

    pub fn log_stars(&self, wishes: &[Wish], at: i64) -> Result<(), String> {
        self.write(|tx| {
            for wish in wishes {
                tx.execute(
                    "INSERT INTO star_log (at, track, before, rating) VALUES (?1, ?2, ?3, ?4)",
                    (at, &wish.track, wish.before, wish.rating),
                )
                .map_err(text)?;
            }
            Ok(())
        })
    }

    pub fn star_log(&self) -> Result<Vec<(i64, Wish)>, String> {
        let db = self.lock();
        let mut query = db
            .prepare("SELECT at, track, before, rating FROM star_log ORDER BY n")
            .map_err(text)?;
        let rows = query
            .query_map([], |row| {
                let wish = Wish {
                    track: row.get(1)?,
                    before: row.get(2)?,
                    rating: row.get(3)?,
                };
                Ok((row.get(0)?, wish))
            })
            .map_err(text)?;
        rows.map(|row| row.map_err(text)).collect()
    }

    fn lock(&self) -> MutexGuard<'_, Connection> {
        // An unfinished transaction is rolled back when dropped, so a poisoned lock is sound.
        self.db.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn write<T>(&self, work: impl FnOnce(&Transaction) -> Result<T, String>) -> Result<T, String> {
        let mut db = self.lock();
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(text)?;
        let value = work(&tx)?;
        tx.commit().map_err(text)?;
        Ok(value)
    }
}

fn text(error: impl Display) -> String {
    error.to_string()
}

fn connect(path: &Path) -> Result<Connection, String> {
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let db = Connection::open_with_flags(path, flags).map_err(text)?;
    // Plain fsync on a Mac does not reach the disk.
    db.pragma_update(None, "fullfsync", true).map_err(text)?;
    Ok(db)
}

// Built aside and linked into place, so the file at `path` is never half made.
fn create(path: &Path, instance: &str) -> Result<(), String> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(text)?
        .as_nanos();
    let mut name = OsString::from(path);
    name.push(format!(".new-{}-{nanos}", std::process::id()));
    let aside = PathBuf::from(name);
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&aside)
        .map_err(text)?;
    let made = build(&aside, instance).and_then(|()| match fs::hard_link(&aside, path) {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => Err(text(e)),
        _ => Ok(()),
    });
    let removed = fs::remove_file(&aside).map_err(text);
    made.and(removed)?;
    let folder = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    File::open(folder).and_then(|f| f.sync_all()).map_err(text)
}

fn build(path: &Path, instance: &str) -> Result<(), String> {
    let mut db = connect(path)?;
    let tx = db.transaction().map_err(text)?;
    tx.execute_batch(
        "CREATE TABLE meta (instance TEXT NOT NULL);
         CREATE TABLE listens (id TEXT PRIMARY KEY, body TEXT NOT NULL, mark TEXT, step INTEGER);
         CREATE TABLE steps (n INTEGER PRIMARY KEY, body TEXT NOT NULL, open INTEGER NOT NULL);",
    )
    .map_err(text)?;
    tx.execute("INSERT INTO meta (instance) VALUES (?1)", [instance])
        .map_err(text)?;
    tx.pragma_update(None, "application_id", APPLICATION_ID)
        .map_err(text)?;
    tx.pragma_update(None, "user_version", VERSION)
        .map_err(text)?;
    tx.commit().map_err(text)
}

fn check_header(path: &Path) -> Result<(), String> {
    let mut header = [0; 100];
    File::open(path)
        .and_then(|mut file| file.read_exact(&mut header))
        .map_err(|e| format!("not a ledger: {e}"))?;
    if header.starts_with(b"SQLite format 3\0") && header[68..72] == APPLICATION_ID.to_be_bytes() {
        Ok(())
    } else {
        Err("not a ledger".to_string())
    }
}

fn open_steps(db: &Connection) -> Result<Vec<(i64, Step)>, String> {
    let mut query = db
        .prepare("SELECT n, body FROM steps WHERE open = 1 ORDER BY n")
        .map_err(text)?;
    let rows = query
        .query_map([], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(text)?;
    rows.map(|row| {
        let (n, body) = row.map_err(text)?;
        Ok((n, serde_json::from_str(&body).map_err(text)?))
    })
    .collect()
}

fn close(tx: &Transaction, n: i64) -> Result<(), String> {
    let closed = tx
        .execute("UPDATE steps SET open = 0 WHERE n = ?1 AND open = 1", [n])
        .map_err(text)?;
    if closed == 1 {
        Ok(())
    } else {
        Err(format!("no open step {n}"))
    }
}
