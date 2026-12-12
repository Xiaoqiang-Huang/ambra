CREATE TABLE IF NOT EXISTS schema_migrations (
  version INTEGER PRIMARY KEY,
  applied_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS app_meta (
  key TEXT PRIMARY KEY,
  value TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

-- ==================== 1. Vault Documents & Backlinks ====================
CREATE TABLE IF NOT EXISTS documents (
  path TEXT PRIMARY KEY,
  title TEXT NOT NULL,
  frontmatter_json TEXT NOT NULL DEFAULT '{}',
  tags_json TEXT NOT NULL DEFAULT '[]',
  ai_excluded INTEGER NOT NULL DEFAULT 0,
  word_count INTEGER NOT NULL DEFAULT 0,
  content_hash TEXT NOT NULL,
  mtime_ms INTEGER NOT NULL,
  indexed_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS doc_links (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  source_path TEXT NOT NULL REFERENCES documents(path) ON DELETE CASCADE,
  target_raw TEXT NOT NULL,
  target_path TEXT,
  alias TEXT
);
CREATE INDEX IF NOT EXISTS idx_doc_links_source ON doc_links(source_path);
CREATE INDEX IF NOT EXISTS idx_doc_links_target ON doc_links(target_path);

CREATE TABLE IF NOT EXISTS doc_chunks (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  doc_path TEXT NOT NULL REFERENCES documents(path) ON DELETE CASCADE,
  heading TEXT NOT NULL DEFAULT '',
  chunk_index INTEGER NOT NULL,
  content TEXT NOT NULL,
  content_hash TEXT NOT NULL,
  embedding_status TEXT NOT NULL DEFAULT 'pending'
);
CREATE INDEX IF NOT EXISTS idx_doc_chunks_path ON doc_chunks(doc_path);
CREATE INDEX IF NOT EXISTS idx_doc_chunks_status ON doc_chunks(embedding_status);

CREATE VIRTUAL TABLE IF NOT EXISTS fts_doc_chunks USING fts5(
  content,
  heading,
  doc_path,
  content='doc_chunks',
  content_rowid='id',
  tokenize='unicode61'
);

CREATE TRIGGER IF NOT EXISTS trg_doc_chunks_ai AFTER INSERT ON doc_chunks BEGIN
  INSERT INTO fts_doc_chunks(rowid, content, heading, doc_path)
  VALUES (new.id, new.content, new.heading, new.doc_path);
END;

CREATE TRIGGER IF NOT EXISTS trg_doc_chunks_ad AFTER DELETE ON doc_chunks BEGIN
  INSERT INTO fts_doc_chunks(fts_doc_chunks, rowid, content, heading, doc_path)
  VALUES ('delete', old.id, old.content, old.heading, old.doc_path);
END;

CREATE TRIGGER IF NOT EXISTS trg_doc_chunks_au AFTER UPDATE ON doc_chunks BEGIN
  INSERT INTO fts_doc_chunks(fts_doc_chunks, rowid, content, heading, doc_path)
  VALUES ('delete', old.id, old.content, old.heading, old.doc_path);
  INSERT INTO fts_doc_chunks(rowid, content, heading, doc_path)
  VALUES (new.id, new.content, new.heading, new.doc_path);
END;

-- ==================== 2. 4-Layer Memory & Bitemporal Core ====================
CREATE TABLE IF NOT EXISTS core_memory_blocks (
  slot TEXT PRIMARY KEY,
  content TEXT NOT NULL,
  max_chars INTEGER NOT NULL DEFAULT 1500,
  updated_at TEXT NOT NULL
);

INSERT OR IGNORE INTO core_memory_blocks (slot, content, max_chars, updated_at) VALUES
  ('persona_identity', '', 1500, strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
  ('user_profile', '', 1500, strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
  ('active_boundaries', '', 1500, strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
  ('mental_model_digest', '', 1500, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'));

CREATE TABLE IF NOT EXISTS persona_memories (
  rowid_key INTEGER PRIMARY KEY AUTOINCREMENT,
  id TEXT NOT NULL UNIQUE,
  dimension TEXT NOT NULL,
  memory_role TEXT NOT NULL DEFAULT 'self',
  title TEXT NOT NULL,
  content TEXT NOT NULL,
  horizon TEXT NOT NULL DEFAULT 'long-term',
  status TEXT NOT NULL DEFAULT 'active',
  confidence REAL NOT NULL DEFAULT 0.80,
  weight REAL NOT NULL DEFAULT 0.70,
  salience REAL NOT NULL DEFAULT 0.50,
  recall_count INTEGER NOT NULL DEFAULT 0,
  last_recalled_at TEXT,
  valid_at TEXT NOT NULL,
  invalid_at TEXT,
  created_at TEXT NOT NULL,
  expired_at TEXT,
  evolution_prev_id TEXT,
  evolution_reason TEXT,
  scene_id TEXT,
  source_refs_json TEXT NOT NULL DEFAULT '[]',
  tags_json TEXT NOT NULL DEFAULT '[]',
  fingerprint TEXT NOT NULL UNIQUE,
  embedding_status TEXT NOT NULL DEFAULT 'pending',
  updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_pmem_dim_status ON persona_memories(dimension, status);
CREATE INDEX IF NOT EXISTS idx_pmem_role ON persona_memories(memory_role, status);
CREATE INDEX IF NOT EXISTS idx_pmem_status_emb ON persona_memories(embedding_status);

CREATE VIRTUAL TABLE IF NOT EXISTS fts_persona_memories USING fts5(
  title,
  content,
  tags_json,
  content='persona_memories',
  content_rowid='rowid_key',
  tokenize='unicode61'
);

CREATE TRIGGER IF NOT EXISTS trg_persona_memories_ai AFTER INSERT ON persona_memories BEGIN
  INSERT INTO fts_persona_memories(rowid, title, content, tags_json)
  VALUES (new.rowid_key, new.title, new.content, new.tags_json);
END;

CREATE TRIGGER IF NOT EXISTS trg_persona_memories_ad AFTER DELETE ON persona_memories BEGIN
  INSERT INTO fts_persona_memories(fts_persona_memories, rowid, title, content, tags_json)
  VALUES ('delete', old.rowid_key, old.title, old.content, old.tags_json);
END;

CREATE TRIGGER IF NOT EXISTS trg_persona_memories_au AFTER UPDATE ON persona_memories BEGIN
  INSERT INTO fts_persona_memories(fts_persona_memories, rowid, title, content, tags_json)
  VALUES ('delete', old.rowid_key, old.title, old.content, old.tags_json);
  INSERT INTO fts_persona_memories(rowid, title, content, tags_json)
  VALUES (new.rowid_key, new.title, new.content, new.tags_json);
END;

CREATE TABLE IF NOT EXISTS memory_scenes (
  id TEXT PRIMARY KEY,
  title TEXT NOT NULL,
  summary TEXT NOT NULL,
  dimension TEXT NOT NULL,
  member_count INTEGER NOT NULL DEFAULT 0,
  updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS memory_candidates (
  id TEXT PRIMARY KEY,
  dimension TEXT NOT NULL,
  memory_role TEXT NOT NULL DEFAULT 'self',
  title TEXT NOT NULL,
  content TEXT NOT NULL,
  horizon TEXT NOT NULL DEFAULT 'long-term',
  confidence REAL NOT NULL,
  salience REAL NOT NULL DEFAULT 0.50,
  source_refs_json TEXT NOT NULL DEFAULT '[]',
  suppression_hash TEXT NOT NULL,
  status TEXT NOT NULL DEFAULT 'pending',
  promoted_memory_id TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_cand_status ON memory_candidates(status);

CREATE TABLE IF NOT EXISTS memory_tombstones (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  target_id TEXT,
  fingerprint TEXT,
  suppression_hash TEXT,
  normalized_content_hash TEXT NOT NULL,
  reason TEXT NOT NULL,
  created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_tombstone_fp ON memory_tombstones(fingerprint);
CREATE INDEX IF NOT EXISTS idx_tombstone_supp ON memory_tombstones(suppression_hash);
CREATE INDEX IF NOT EXISTS idx_tombstone_norm ON memory_tombstones(normalized_content_hash);

-- ==================== 3. Companion State, Open Loops & Chats ====================
CREATE TABLE IF NOT EXISTS companion_state (
  id INTEGER PRIMARY KEY CHECK (id = 1),
  relation_mode TEXT NOT NULL DEFAULT 'twin',
  mood_valence REAL NOT NULL DEFAULT 0.15,
  mood_arousal REAL NOT NULL DEFAULT 0.25,
  mood_label TEXT NOT NULL DEFAULT 'calm',
  mood_reason TEXT NOT NULL DEFAULT '',
  last_user_interaction_at TEXT,
  last_proactive_at TEXT,
  today_proactive_date TEXT,
  today_proactive_count INTEGER NOT NULL DEFAULT 0,
  updated_at TEXT NOT NULL
);

INSERT OR IGNORE INTO companion_state (id, updated_at)
VALUES (1, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'));

CREATE TABLE IF NOT EXISTS companion_open_loops (
  id TEXT PRIMARY KEY,
  topic TEXT NOT NULL,
  detail TEXT NOT NULL DEFAULT '',
  emotional_weight REAL NOT NULL DEFAULT 0.60,
  due_after TEXT NOT NULL,
  expires_at TEXT NOT NULL,
  source_ref TEXT,
  status TEXT NOT NULL DEFAULT 'open',
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_loops_status_due ON companion_open_loops(status, due_after);

CREATE TABLE IF NOT EXISTS chat_sessions (
  id TEXT PRIMARY KEY,
  title TEXT NOT NULL,
  mode TEXT NOT NULL DEFAULT 'companion',
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS chat_messages (
  id TEXT PRIMARY KEY,
  session_id TEXT NOT NULL REFERENCES chat_sessions(id) ON DELETE CASCADE,
  role TEXT NOT NULL,
  bubbles_json TEXT NOT NULL,
  inner_thought TEXT,
  citations_json TEXT NOT NULL DEFAULT '[]',
  origin TEXT NOT NULL DEFAULT 'dialogue',
  created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_chat_msg_session ON chat_messages(session_id, created_at);

-- ==================== 4. Screen Activity Blocks & Budget Ledger ====================
CREATE TABLE IF NOT EXISTS screen_activity_blocks (
  rowid_key INTEGER PRIMARY KEY AUTOINCREMENT,
  id TEXT NOT NULL UNIQUE,
  date TEXT NOT NULL,
  start_at TEXT NOT NULL,
  end_at TEXT NOT NULL,
  duration_sec INTEGER NOT NULL,
  category TEXT NOT NULL,
  topic TEXT NOT NULL,
  summary TEXT NOT NULL,
  matched_doc_path TEXT,
  focus_score INTEGER NOT NULL,
  stuck_signal INTEGER NOT NULL DEFAULT 0,
  stuck_hint TEXT,
  apps_json TEXT NOT NULL,
  keywords_json TEXT NOT NULL,
  analysis_mode TEXT NOT NULL,
  merged_batches INTEGER NOT NULL DEFAULT 1,
  embedding_status TEXT NOT NULL DEFAULT 'pending',
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_screen_blocks_date ON screen_activity_blocks(date, start_at);
CREATE INDEX IF NOT EXISTS idx_screen_blocks_end_at ON screen_activity_blocks(end_at);

CREATE VIRTUAL TABLE IF NOT EXISTS fts_screen_activities USING fts5(
  topic,
  summary,
  keywords_json,
  content='screen_activity_blocks',
  content_rowid='rowid_key',
  tokenize='unicode61'
);

CREATE TRIGGER IF NOT EXISTS trg_screen_activities_ai AFTER INSERT ON screen_activity_blocks BEGIN
  INSERT INTO fts_screen_activities(rowid, topic, summary, keywords_json)
  VALUES (new.rowid_key, new.topic, new.summary, new.keywords_json);
END;

CREATE TRIGGER IF NOT EXISTS trg_screen_activities_ad AFTER DELETE ON screen_activity_blocks BEGIN
  INSERT INTO fts_screen_activities(fts_screen_activities, rowid, topic, summary, keywords_json)
  VALUES ('delete', old.rowid_key, old.topic, old.summary, old.keywords_json);
END;

CREATE TRIGGER IF NOT EXISTS trg_screen_activities_au AFTER UPDATE ON screen_activity_blocks BEGIN
  INSERT INTO fts_screen_activities(fts_screen_activities, rowid, topic, summary, keywords_json)
  VALUES ('delete', old.rowid_key, old.topic, old.summary, old.keywords_json);
  INSERT INTO fts_screen_activities(rowid, topic, summary, keywords_json)
  VALUES (new.rowid_key, new.topic, new.summary, new.keywords_json);
END;

CREATE TABLE IF NOT EXISTS daily_budget_ledger (
  date TEXT NOT NULL,
  bucket TEXT NOT NULL,
  calls_used INTEGER NOT NULL DEFAULT 0,
  tokens_in INTEGER NOT NULL DEFAULT 0,
  tokens_out INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (date, bucket)
);
