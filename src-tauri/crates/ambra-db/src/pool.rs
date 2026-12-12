use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use ambra_core::AmbraError;
use rusqlite::{Connection, OpenFlags};

use crate::actor::DbWriteActor;
use crate::apply_pragmas;

pub const READ_POOL_SIZE: usize = 4;

#[derive(Clone, Debug)]
pub enum DbReadPool {
    File {
        conns: Vec<Arc<Mutex<Connection>>>,
        next: Arc<AtomicUsize>,
    },
    InMemory(DbWriteActor),
}

impl DbReadPool {
    pub fn open_file(path: &Path, size: usize) -> Result<Self, AmbraError> {
        let count = size.max(1);
        let mut conns = Vec::with_capacity(count);
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;

        for _ in 0..count {
            let conn = Connection::open_with_flags(path, flags).map_err(|e| {
                AmbraError::Database(format!(
                    "Failed to open read-only DB connection '{}': {e}",
                    path.display()
                ))
            })?;
            apply_pragmas(&conn)?;
            conns.push(Arc::new(Mutex::new(conn)));
        }

        Ok(Self::File {
            conns,
            next: Arc::new(AtomicUsize::new(0)),
        })
    }

    pub fn from_in_memory(actor: DbWriteActor) -> Self {
        Self::InMemory(actor)
    }

    pub fn pool_size(&self) -> usize {
        match self {
            Self::File { conns, .. } => conns.len(),
            Self::InMemory(_) => 1,
        }
    }

    pub async fn read<F, T>(&self, f: F) -> Result<T, AmbraError>
    where
        F: FnOnce(&Connection) -> Result<T, AmbraError> + Send + 'static,
        T: Send + 'static,
    {
        match self {
            Self::InMemory(actor) => actor.read(f).await,
            Self::File { conns, next } => {
                let idx = next.fetch_add(1, Ordering::Relaxed) % conns.len();
                let conn = Arc::clone(&conns[idx]);
                tokio::task::spawn_blocking(move || {
                    let guard = conn.lock().map_err(|_| {
                        AmbraError::Database("Read pool connection mutex poisoned".to_string())
                    })?;
                    f(&guard)
                })
                .await
                .map_err(|e| AmbraError::Database(format!("Read task join failed: {e}")))?
            }
        }
    }
}
