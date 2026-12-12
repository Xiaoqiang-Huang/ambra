use std::panic::{catch_unwind, AssertUnwindSafe};

use ambra_core::AmbraError;
use rusqlite::Connection;
use tokio::sync::{mpsc, oneshot};

pub const WRITE_CHANNEL_CAPACITY: usize = 512;

type BoxedConnectionJob = Box<dyn FnOnce(&mut Connection) + Send>;

enum ActorMessage {
    Write(BoxedConnectionJob),
    Read(BoxedConnectionJob),
}

#[derive(Clone, Debug)]
pub struct DbWriteActor {
    tx: mpsc::Sender<ActorMessage>,
}

impl DbWriteActor {
    pub fn spawn(mut conn: Connection) -> Self {
        let (tx, mut rx) = mpsc::channel::<ActorMessage>(WRITE_CHANNEL_CAPACITY);

        std::thread::Builder::new()
            .name("ambra-db-writer".to_string())
            .spawn(move || {
                while let Some(msg) = rx.blocking_recv() {
                    match msg {
                        ActorMessage::Write(job) | ActorMessage::Read(job) => {
                            job(&mut conn);
                        }
                    }
                }
            })
            .expect("failed to spawn ambra-db writer thread");

        Self { tx }
    }

    pub async fn write<F, T>(&self, f: F) -> Result<T, AmbraError>
    where
        F: FnOnce(&mut Connection) -> Result<T, AmbraError> + Send + 'static,
        T: Send + 'static,
    {
        let (resp_tx, resp_rx) = oneshot::channel();
        let job: BoxedConnectionJob = Box::new(move |conn: &mut Connection| {
            let result = execute_write_tx(conn, f);
            let _ = resp_tx.send(result);
        });

        self.tx
            .send(ActorMessage::Write(job))
            .await
            .map_err(|_| AmbraError::Database("DbWriteActor channel is closed".to_string()))?;

        resp_rx
            .await
            .map_err(|_| AmbraError::Database("DbWriteActor dropped write response".to_string()))?
    }

    pub async fn read<F, T>(&self, f: F) -> Result<T, AmbraError>
    where
        F: FnOnce(&Connection) -> Result<T, AmbraError> + Send + 'static,
        T: Send + 'static,
    {
        let (resp_tx, resp_rx) = oneshot::channel();
        let job: BoxedConnectionJob = Box::new(move |conn: &mut Connection| {
            let outcome = catch_unwind(AssertUnwindSafe(|| f(conn)));
            let result = match outcome {
                Ok(res) => res,
                Err(_) => Err(AmbraError::Database(
                    "Database read closure panicked".to_string(),
                )),
            };
            let _ = resp_tx.send(result);
        });

        self.tx
            .send(ActorMessage::Read(job))
            .await
            .map_err(|_| AmbraError::Database("DbWriteActor channel is closed".to_string()))?;

        resp_rx
            .await
            .map_err(|_| AmbraError::Database("DbWriteActor dropped read response".to_string()))?
    }

    pub async fn flush(&self) -> Result<(), AmbraError> {
        self.read(|_| Ok(())).await
    }
}

pub fn execute_write_tx<F, T>(conn: &mut Connection, f: F) -> Result<T, AmbraError>
where
    F: FnOnce(&mut Connection) -> Result<T, AmbraError>,
{
    conn.execute_batch("BEGIN IMMEDIATE;")
        .map_err(|e| AmbraError::Database(format!("Failed to begin IMMEDIATE transaction: {e}")))?;

    let outcome = catch_unwind(AssertUnwindSafe(|| f(conn)));
    match outcome {
        Ok(Ok(val)) => {
            if let Err(e) = conn.execute_batch("COMMIT;") {
                let _ = conn.execute_batch("ROLLBACK;");
                return Err(AmbraError::Database(format!(
                    "Failed to commit transaction: {e}"
                )));
            }
            Ok(val)
        }
        Ok(Err(err)) => {
            let _ = conn.execute_batch("ROLLBACK;");
            Err(err)
        }
        Err(_) => {
            let _ = conn.execute_batch("ROLLBACK;");
            Err(AmbraError::Database(
                "Database write closure panicked".to_string(),
            ))
        }
    }
}
