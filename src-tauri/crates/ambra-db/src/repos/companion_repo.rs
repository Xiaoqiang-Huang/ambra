use ambra_core::config::RelationMode;
use ambra_core::dto::{
    ChatMessageDto, ChatSessionDto, ChatSessionMode, CompanionStateDto, MessageOrigin, OpenLoopDto,
    OpenLoopStatus,
};
use ambra_core::{new_prefixed_id, AmbraError};
use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};

use crate::repos::{
    chat_session_mode_to_str, message_origin_to_str, open_loop_status_to_str, parse_json_vec,
    relation_mode_to_str, str_to_chat_session_mode, str_to_message_origin, str_to_open_loop_status,
    str_to_relation_mode,
};
use crate::DbHandle;

#[derive(Debug, Clone, Default)]
pub struct CompanionStateUpdate {
    pub relation_mode: Option<RelationMode>,
    pub mood_valence: Option<f64>,
    pub mood_arousal: Option<f64>,
    pub mood_label: Option<String>,
    pub mood_reason: Option<String>,
    pub last_user_interaction_at: Option<String>,
    pub last_proactive_at: Option<String>,
    pub today_proactive_date: Option<String>,
    pub today_proactive_count: Option<u32>,
}

#[derive(Debug, Clone)]
pub struct NewOpenLoop {
    pub id: Option<String>,
    pub topic: String,
    pub detail: String,
    pub emotional_weight: f64,
    pub due_after: String,
    pub expires_at: String,
    pub source_ref: Option<String>,
}

#[derive(Debug, Clone)]
pub struct NewChatMessage {
    pub id: Option<String>,
    pub session_id: String,
    pub role: String,
    pub bubbles: Vec<String>,
    pub inner_thought: Option<String>,
    pub citations: Vec<String>,
    pub origin: MessageOrigin,
}

#[derive(Clone, Debug)]
pub struct CompanionRepo {
    db: DbHandle,
}

impl CompanionRepo {
    pub fn new(db: DbHandle) -> Self {
        Self { db }
    }

    pub async fn get_state(&self) -> Result<CompanionStateDto, AmbraError> {
        self.db.read(get_state_read).await
    }

    pub async fn update_state(
        &self,
        update: CompanionStateUpdate,
    ) -> Result<CompanionStateDto, AmbraError> {
        self.db
            .write(move |conn| update_state_tx(conn, &update))
            .await
    }

    pub async fn create_open_loop(&self, input: NewOpenLoop) -> Result<OpenLoopDto, AmbraError> {
        self.db
            .write(move |conn| create_open_loop_tx(conn, &input))
            .await
    }

    pub async fn list_open_loops(
        &self,
        status: Option<OpenLoopStatus>,
    ) -> Result<Vec<OpenLoopDto>, AmbraError> {
        self.db
            .read(move |conn| list_open_loops_read(conn, status))
            .await
    }

    pub async fn update_open_loop_status(
        &self,
        id: String,
        status: OpenLoopStatus,
    ) -> Result<bool, AmbraError> {
        self.db
            .write(move |conn| update_open_loop_status_tx(conn, &id, status))
            .await
    }

    pub async fn delete_open_loop(&self, id: String) -> Result<bool, AmbraError> {
        self.db
            .write(move |conn| {
                let count = conn
                    .execute(
                        "DELETE FROM companion_open_loops WHERE id = ?1",
                        params![id],
                    )
                    .map_err(|e| {
                        AmbraError::Database(format!("Failed to delete open loop: {e}"))
                    })?;
                Ok(count > 0)
            })
            .await
    }

    pub async fn create_session(
        &self,
        title: String,
        mode: ChatSessionMode,
    ) -> Result<ChatSessionDto, AmbraError> {
        self.db
            .write(move |conn| create_session_tx(conn, &title, mode))
            .await
    }

    pub async fn list_sessions(&self) -> Result<Vec<ChatSessionDto>, AmbraError> {
        self.db.read(list_sessions_read).await
    }

    pub async fn get_session(&self, id: String) -> Result<Option<ChatSessionDto>, AmbraError> {
        self.db.read(move |conn| get_session_read(conn, &id)).await
    }

    pub async fn rename_session(&self, id: String, title: String) -> Result<bool, AmbraError> {
        self.db
            .write(move |conn| {
                let now = Utc::now().to_rfc3339();
                let count = conn
                    .execute(
                        "UPDATE chat_sessions SET title = ?1, updated_at = ?2 WHERE id = ?3",
                        params![title, now, id],
                    )
                    .map_err(|e| {
                        AmbraError::Database(format!("Failed to rename chat_session: {e}"))
                    })?;
                Ok(count > 0)
            })
            .await
    }

    pub async fn delete_session(&self, id: String) -> Result<bool, AmbraError> {
        self.db
            .write(move |conn| {
                conn.execute(
                    "DELETE FROM chat_messages WHERE session_id = ?1",
                    params![id],
                )
                .map_err(|e| {
                    AmbraError::Database(format!("Failed to delete chat_messages: {e}"))
                })?;
                let count = conn
                    .execute("DELETE FROM chat_sessions WHERE id = ?1", params![id])
                    .map_err(|e| {
                        AmbraError::Database(format!("Failed to delete chat_session: {e}"))
                    })?;
                Ok(count > 0)
            })
            .await
    }

    pub async fn append_message(
        &self,
        input: NewChatMessage,
    ) -> Result<ChatMessageDto, AmbraError> {
        self.db
            .write(move |conn| append_message_tx(conn, &input))
            .await
    }

    pub async fn list_messages(
        &self,
        session_id: String,
    ) -> Result<Vec<ChatMessageDto>, AmbraError> {
        self.db
            .read(move |conn| list_messages_read(conn, &session_id))
            .await
    }

    pub async fn delete_message(&self, id: String) -> Result<bool, AmbraError> {
        self.db
            .write(move |conn| {
                let count = conn
                    .execute("DELETE FROM chat_messages WHERE id = ?1", params![id])
                    .map_err(|e| {
                        AmbraError::Database(format!("Failed to delete chat_message: {e}"))
                    })?;
                Ok(count > 0)
            })
            .await
    }
}

pub fn get_state_read(conn: &Connection) -> Result<CompanionStateDto, AmbraError> {
    conn.query_row(
        "SELECT relation_mode, mood_valence, mood_arousal, mood_label, mood_reason,
                last_user_interaction_at, last_proactive_at, today_proactive_count, updated_at
         FROM companion_state WHERE id = 1",
        [],
        |r| {
            let mode_s: String = r.get(0)?;
            let relation_mode = str_to_relation_mode(&mode_s).map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(
                    0,
                    rusqlite::types::Type::Text,
                    Box::new(e),
                )
            })?;
            let count: i64 = r.get(7)?;
            Ok(CompanionStateDto {
                relation_mode,
                mood_valence: r.get(1)?,
                mood_arousal: r.get(2)?,
                mood_label: r.get(3)?,
                mood_reason: r.get(4)?,
                last_user_interaction_at: r.get(5)?,
                last_proactive_at: r.get(6)?,
                today_proactive_count: count.max(0) as u32,
                updated_at: r.get(8)?,
            })
        },
    )
    .map_err(|e| AmbraError::Database(format!("Failed to query companion_state: {e}")))
}

pub fn update_state_tx(
    conn: &mut Connection,
    update: &CompanionStateUpdate,
) -> Result<CompanionStateDto, AmbraError> {
    let now = Utc::now().to_rfc3339();
    let current = get_state_read(conn)?;

    let relation_mode = update.relation_mode.unwrap_or(current.relation_mode);
    let mood_valence = update
        .mood_valence
        .unwrap_or(current.mood_valence)
        .clamp(-1.0, 1.0);
    let mood_arousal = update
        .mood_arousal
        .unwrap_or(current.mood_arousal)
        .clamp(0.0, 1.0);
    let mood_label = update.mood_label.as_deref().unwrap_or(&current.mood_label);
    let mood_reason = update
        .mood_reason
        .as_deref()
        .unwrap_or(&current.mood_reason);

    conn.execute(
        "UPDATE companion_state SET
            relation_mode = ?1,
            mood_valence = ?2,
            mood_arousal = ?3,
            mood_label = ?4,
            mood_reason = ?5,
            last_user_interaction_at = COALESCE(?6, last_user_interaction_at),
            last_proactive_at = COALESCE(?7, last_proactive_at),
            today_proactive_date = COALESCE(?8, today_proactive_date),
            today_proactive_count = COALESCE(?9, today_proactive_count),
            updated_at = ?10
         WHERE id = 1",
        params![
            relation_mode_to_str(relation_mode),
            mood_valence,
            mood_arousal,
            mood_label,
            mood_reason,
            update.last_user_interaction_at,
            update.last_proactive_at,
            update.today_proactive_date,
            update.today_proactive_count.map(|c| c as i64),
            now
        ],
    )
    .map_err(|e| AmbraError::Database(format!("Failed to update companion_state: {e}")))?;

    get_state_read(conn)
}

pub fn create_open_loop_tx(
    conn: &mut Connection,
    input: &NewOpenLoop,
) -> Result<OpenLoopDto, AmbraError> {
    let now = Utc::now().to_rfc3339();
    let id = input.id.clone().unwrap_or_else(|| new_prefixed_id("loop"));

    conn.execute(
        "INSERT INTO companion_open_loops (
            id, topic, detail, emotional_weight, due_after, expires_at,
            source_ref, status, created_at, updated_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'open', ?8, ?8)",
        params![
            id,
            input.topic,
            input.detail,
            input.emotional_weight.clamp(0.0, 1.0),
            input.due_after,
            input.expires_at,
            input.source_ref,
            now
        ],
    )
    .map_err(|e| AmbraError::Database(format!("Failed to insert open_loop: {e}")))?;

    get_open_loop_read(conn, &id)?.ok_or_else(|| {
        AmbraError::Database(format!("Inserted open_loop '{id}' could not be read back"))
    })
}

fn map_open_loop_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<OpenLoopDto> {
    let status_s: String = r.get(7)?;
    let status = str_to_open_loop_status(&status_s).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(7, rusqlite::types::Type::Text, Box::new(e))
    })?;
    Ok(OpenLoopDto {
        id: r.get(0)?,
        topic: r.get(1)?,
        detail: r.get(2)?,
        emotional_weight: r.get(3)?,
        due_after: r.get(4)?,
        expires_at: r.get(5)?,
        source_ref: r.get(6)?,
        status,
        created_at: r.get(8)?,
        updated_at: r.get(9)?,
    })
}

fn get_open_loop_read(conn: &Connection, id: &str) -> Result<Option<OpenLoopDto>, AmbraError> {
    conn.query_row(
        "SELECT id, topic, detail, emotional_weight, due_after, expires_at,
                source_ref, status, created_at, updated_at
         FROM companion_open_loops WHERE id = ?1",
        params![id],
        map_open_loop_row,
    )
    .optional()
    .map_err(|e| AmbraError::Database(format!("Failed to read open_loop '{id}': {e}")))
}

pub fn list_open_loops_read(
    conn: &Connection,
    status: Option<OpenLoopStatus>,
) -> Result<Vec<OpenLoopDto>, AmbraError> {
    let mut sql = "SELECT id, topic, detail, emotional_weight, due_after, expires_at,
                          source_ref, status, created_at, updated_at
                   FROM companion_open_loops"
        .to_string();
    let mut bind: Vec<String> = Vec::new();
    if let Some(st) = status {
        sql.push_str(" WHERE status = ?1");
        bind.push(open_loop_status_to_str(st).to_string());
    }
    sql.push_str(" ORDER BY due_after ASC, created_at DESC");

    let mut stmt = conn
        .prepare(&sql)
        .map_err(|e| AmbraError::Database(format!("Failed to prepare list_open_loops: {e}")))?;
    let rows = stmt
        .query_map(rusqlite::params_from_iter(bind), map_open_loop_row)
        .map_err(|e| AmbraError::Database(format!("Failed to query list_open_loops: {e}")))?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| AmbraError::Database(format!("Failed reading open_loop: {e}")))?);
    }
    Ok(out)
}

pub fn update_open_loop_status_tx(
    conn: &mut Connection,
    id: &str,
    status: OpenLoopStatus,
) -> Result<bool, AmbraError> {
    let now = Utc::now().to_rfc3339();
    let count = conn
        .execute(
            "UPDATE companion_open_loops SET status = ?1, updated_at = ?2 WHERE id = ?3",
            params![open_loop_status_to_str(status), now, id],
        )
        .map_err(|e| AmbraError::Database(format!("Failed to update open_loop status: {e}")))?;
    Ok(count > 0)
}

pub fn create_session_tx(
    conn: &mut Connection,
    title: &str,
    mode: ChatSessionMode,
) -> Result<ChatSessionDto, AmbraError> {
    let now = Utc::now().to_rfc3339();
    let id = new_prefixed_id("sess");
    conn.execute(
        "INSERT INTO chat_sessions (id, title, mode, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?4)",
        params![id, title, chat_session_mode_to_str(mode), now],
    )
    .map_err(|e| AmbraError::Database(format!("Failed to create chat_session: {e}")))?;

    get_session_read(conn, &id)?.ok_or_else(|| {
        AmbraError::Database(format!(
            "Created chat_session '{id}' could not be read back"
        ))
    })
}

fn map_session_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<ChatSessionDto> {
    let mode_s: String = r.get(2)?;
    let mode = str_to_chat_session_mode(&mode_s).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(2, rusqlite::types::Type::Text, Box::new(e))
    })?;
    Ok(ChatSessionDto {
        id: r.get(0)?,
        title: r.get(1)?,
        mode,
        created_at: r.get(3)?,
        updated_at: r.get(4)?,
    })
}

pub fn get_session_read(conn: &Connection, id: &str) -> Result<Option<ChatSessionDto>, AmbraError> {
    conn.query_row(
        "SELECT id, title, mode, created_at, updated_at FROM chat_sessions WHERE id = ?1",
        params![id],
        map_session_row,
    )
    .optional()
    .map_err(|e| AmbraError::Database(format!("Failed to query chat_session '{id}': {e}")))
}

pub fn list_sessions_read(conn: &Connection) -> Result<Vec<ChatSessionDto>, AmbraError> {
    let mut stmt = conn
        .prepare(
            "SELECT id, title, mode, created_at, updated_at
             FROM chat_sessions ORDER BY updated_at DESC",
        )
        .map_err(|e| AmbraError::Database(format!("Failed to prepare list_sessions: {e}")))?;
    let rows = stmt
        .query_map([], map_session_row)
        .map_err(|e| AmbraError::Database(format!("Failed to query list_sessions: {e}")))?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| AmbraError::Database(format!("Failed reading chat_session: {e}")))?);
    }
    Ok(out)
}

pub fn append_message_tx(
    conn: &mut Connection,
    input: &NewChatMessage,
) -> Result<ChatMessageDto, AmbraError> {
    let now = Utc::now().to_rfc3339();
    let id = input.id.clone().unwrap_or_else(|| new_prefixed_id("msg"));
    let bubbles_json = serde_json::to_string(&input.bubbles)
        .map_err(|e| AmbraError::Validation(format!("Failed to serialize bubbles: {e}")))?;
    let citations_json = serde_json::to_string(&input.citations)
        .map_err(|e| AmbraError::Validation(format!("Failed to serialize citations: {e}")))?;

    conn.execute(
        "INSERT INTO chat_messages (
            id, session_id, role, bubbles_json, inner_thought, citations_json, origin, created_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            id,
            input.session_id,
            input.role,
            bubbles_json,
            input.inner_thought,
            citations_json,
            message_origin_to_str(input.origin),
            now
        ],
    )
    .map_err(|e| AmbraError::Database(format!("Failed to insert chat_message: {e}")))?;

    conn.execute(
        "UPDATE chat_sessions SET updated_at = ?1 WHERE id = ?2",
        params![now, input.session_id],
    )
    .map_err(|e| AmbraError::Database(format!("Failed to touch chat_session updated_at: {e}")))?;

    Ok(ChatMessageDto {
        id,
        session_id: input.session_id.clone(),
        role: input.role.clone(),
        bubbles: input.bubbles.clone(),
        inner_thought: input.inner_thought.clone(),
        citations: input.citations.clone(),
        origin: input.origin,
        created_at: now,
    })
}

pub fn list_messages_read(
    conn: &Connection,
    session_id: &str,
) -> Result<Vec<ChatMessageDto>, AmbraError> {
    let mut stmt = conn
        .prepare(
            "SELECT id, session_id, role, bubbles_json, inner_thought,
                    citations_json, origin, created_at
             FROM chat_messages
             WHERE session_id = ?1
             ORDER BY created_at ASC, rowid ASC",
        )
        .map_err(|e| AmbraError::Database(format!("Failed to prepare list_messages: {e}")))?;
    let rows = stmt
        .query_map(params![session_id], |r| {
            let bubbles_raw: String = r.get(3)?;
            let citations_raw: String = r.get(5)?;
            let origin_s: String = r.get(6)?;
            let origin = str_to_message_origin(&origin_s).map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(
                    6,
                    rusqlite::types::Type::Text,
                    Box::new(e),
                )
            })?;
            Ok(ChatMessageDto {
                id: r.get(0)?,
                session_id: r.get(1)?,
                role: r.get(2)?,
                bubbles: parse_json_vec(&bubbles_raw),
                inner_thought: r.get(4)?,
                citations: parse_json_vec(&citations_raw),
                origin,
                created_at: r.get(7)?,
            })
        })
        .map_err(|e| AmbraError::Database(format!("Failed to query list_messages: {e}")))?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| AmbraError::Database(format!("Failed reading chat_message: {e}")))?);
    }
    Ok(out)
}
