use std::sync::Once;

use ambra_core::AmbraError;
use rusqlite::Connection;
use tokio::sync::mpsc;

static INIT_SQLITE_VEC: Once = Once::new();

pub type WriteSignalSender = mpsc::Sender<()>;

pub fn register_sqlite_vec() {
    INIT_SQLITE_VEC.call_once(|| unsafe {
        #[allow(clippy::missing_transmute_annotations)]
        rusqlite::ffi::sqlite3_auto_extension(Some(std::mem::transmute(
            sqlite_vec::sqlite3_vec_init as *const (),
        )));
    });
}

#[derive(Debug, Clone)]
pub struct DbHandle {
    pub path: String,
}

impl DbHandle {
    pub fn open_in_memory() -> Result<Connection, AmbraError> {
        register_sqlite_vec();
        let conn = Connection::open_in_memory()
            .map_err(|e| AmbraError::Database(format!("Failed to open in-memory DB: {e}")))?;
        apply_pragmas(&conn)?;
        Ok(conn)
    }
}

pub fn apply_pragmas(conn: &Connection) -> Result<(), AmbraError> {
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         PRAGMA foreign_keys = ON;
         PRAGMA busy_timeout = 5000;
         PRAGMA cache_size = -16000;",
    )
    .map_err(|e| AmbraError::Database(format!("Failed to apply SQLite PRAGMAs: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_in_memory_db_with_sqlite_vec_and_fts5() {
        let conn = DbHandle::open_in_memory().unwrap();
        let vec_ver: String = conn
            .query_row("SELECT vec_version()", [], |row| row.get(0))
            .unwrap();
        assert!(!vec_ver.is_empty());

        conn.execute_batch("CREATE VIRTUAL TABLE t_fts USING fts5(body, tokenize='unicode61');")
            .unwrap();
    }
}
