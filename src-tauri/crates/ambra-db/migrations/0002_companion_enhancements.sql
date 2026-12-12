-- Migration 0002: Companion relationship growth, persisted pet affinity, and rolling chat session summaries.
ALTER TABLE companion_state ADD COLUMN familiarity_score REAL NOT NULL DEFAULT 10.0;
ALTER TABLE companion_state ADD COLUMN trust_score REAL NOT NULL DEFAULT 10.0;
ALTER TABLE companion_state ADD COLUMN pet_affinity INTEGER NOT NULL DEFAULT 14;

ALTER TABLE chat_sessions ADD COLUMN rolling_summary TEXT;
ALTER TABLE chat_sessions ADD COLUMN summarized_until_msg_id TEXT;
ALTER TABLE chat_sessions ADD COLUMN summarized_count INTEGER NOT NULL DEFAULT 0;
