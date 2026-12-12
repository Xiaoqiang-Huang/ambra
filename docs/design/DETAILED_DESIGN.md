# Ambra（琥珀）详细程序设计文档（Detailed Design Document）

- **文档版本**：`v1.0.0`
- **关联架构文档**：[ARCHITECTURE.md](../architecture/ARCHITECTURE.md)
- **目标读者**：核心研发人员、开源贡献者、Code Reviewer
- **工程红线**：核心业务 Crate 测试覆盖率 **≥ 80%**；单次常规代码提交 **≤ 300 行**；单次 PR **≤ 500–800 行**；严禁跨层循环依赖。

---

## 1. 仓库目录结构与模块职责映射

```text
ambra/
├─ package.json                         # 前端依赖、脚本、commitlint 配置
├─ vite.config.ts                       # Vite 构建配置
├─ tsconfig.json                        # strict 模式 TypeScript 配置
├─ vitest.config.ts                     # 前端单元/组件测试与覆盖率门禁 (80%)
├─ src/                                 # React 19 + TypeScript 前端
│  ├─ main.tsx                          # 应用入口
│  ├─ App.tsx                           # 三栏主壳层 + 首次引导 Gate + 托盘事件桥接
│  ├─ stores/                           # Zustand 状态分片（禁止巨型单 Store）
│  │  ├─ vaultStore.ts                  # 文件树、打开标签页、反向链接、图谱节点
│  │  ├─ editorStore.ts                 # 活动文档内容、脏状态、预览模式、光标大纲
│  │  ├─ companionStore.ts              # 对话流、多气泡派发队列、内心独白开关、圆桌黑板
│  │  ├─ memoryStore.ts                 # 五维记忆列表、L2 候选审核队列、心智模型快照
│  │  ├─ screenSenseStore.ts            # 屏幕感知状态灯、今日活动时间轴、磁盘/预算读数
│  │  └─ settingsStore.ts               # 四槽位模型、陪伴模式、隐私黑名单、主题
│  ├─ editor/                           # 类 Obsidian CodeMirror 6 扩展栈
│  │  ├─ createEditorExtensions.ts      # 扩展组装入口
│  │  ├─ livePreviewPlugin.ts           # 光标行源码 / 离行渲染 Decoration 状态机
│  │  ├─ wikilinkExtension.ts           # [[target|alias]] 高亮、补全、Ctrl/单击跳转
│  │  ├─ taskCheckboxExtension.ts       # 可交互复选框 - [ ] / - [x] 原位回写
│  │  ├─ frontmatterFoldExtension.ts    # YAML 属性区块折叠与元数据徽章
│  │  └─ imagePasteHandler.ts           # 粘贴图片保存至 Vault/Attachments 并插入链接
│  ├─ features/
│  │  ├─ vault/                         # FileTree, QuickSwitcher(Ctrl+O), GlobalSearch, Backlinks, GraphView
│  │  ├─ companion/                     # ChatCabin, BubbleStream, InnerThoughtFold, RoundtablePanel, OpenLoopsBar
│  │  ├─ memory/                        # MemoryAtlas(五维卡片), CandidateReviewQueue, EvolutionTimeline
│  │  ├─ timeline/                      # ActivityTimeline(融合屏幕+Vault), DailyDraftGenerator
│  │  ├─ onboarding/                    # 3 步首次使用极简向导
│  │  └─ settings/                      # ModelSlotsPanel, ScreenSenseConsole, PrivacyBlacklistEditor
│  ├─ components/                       # 原子 UI 组件 (Button, GlassCard, Modal, StatusDot, Toast)
│  ├─ styles/                           # Luminous Glass 昼/夜双生主题 CSS Variables
│  └─ lib/
│     ├─ ipc.ts                         # 类型安全的 Tauri invoke/listen 封装
│     └─ types.ts                       # 与 Rust DTO 严格一一对应的 TypeScript 类型
└─ src-tauri/                           # Rust Cargo Workspace
   ├─ Cargo.toml                        # Workspace 根清单
   ├─ tauri.conf.json                   # Tauri 2 配置（NSIS 中文一键安装、托盘、权限）
   ├─ capabilities/default.json         # Tauri 2 最小权限声明
   ├─ crates/
   │  ├─ ambra-core/                    # Layer 0: DTO、AmbraError、Config、隐私正则、常量
   │  ├─ ambra-db/                      # Layer 1: SQLite WAL、sqlite-vec、FTS5、DbWriteActor、迁移
   │  ├─ ambra-vault/                   # Layer 1: 文件树、Markdown 解析/分块、双链改写、notify 监听
   │  ├─ ambra-ai/                      # Layer 1: OpenAI/Anthropic/Ollama 统一客户端、预算守卫
   │  ├─ ambra-memory/                  # Layer 2: 四层记忆、RRF+ACT-R 召回、冲突演化、墓碑、心智模型
   │  ├─ ambra-vision/                  # Layer 2: L0 窗口/AFK、隐私拦截、xcap+dHash、2x2 拼图、缓存、VLM 批处理
   │  └─ ambra-companion/               # Layer 2: 情绪状态机、伏笔、ProactivePulse、内在议会、气泡切片
   └─ src/                              # Layer 3: 薄壳宿主（命令注册、托盘、全局胶囊、后台调度器）
      ├─ main.rs
      ├─ lib.rs
      ├─ state.rs
      ├─ tray.rs
      └─ commands/                      # 按域拆分的 Tauri Command (vault/memory/companion/screen/settings)
```

---

## 2. 数据库详细设计与并发写入模型（`ambra-db`）

### 2.1 连接配置与 `DbWriteActor` 单写者模式

为彻底根治多线程异步任务（`notify`、`screen_sense`、心跳、用户聊天）并发写入 SQLite 导致的 `SQLITE_BUSY`：
- **初始化 PRAGMA**：
  ```sql
  PRAGMA journal_mode = WAL;
  PRAGMA synchronous = NORMAL;
  PRAGMA foreign_keys = ON;
  PRAGMA busy_timeout = 5000;
  PRAGMA cache_size = -16000; -- 16 MB 页缓存
  ```
- **加载 `sqlite-vec`**：在打开连接前通过 `sqlite3_auto_extension` 注册静态编译的 `sqlite3_vec_init`；
- **读写分离并发模型**：
  - **写路径**：独占 1 条写连接，封装在专职后台线程 `DbWriteActor` 中，通过 `tokio::sync::mpsc::channel::<DbWriteJob>(512)` 顺序执行写事务，并用 `oneshot::Sender<Result<T, AmbraError>>` 回传结果；
  - **读路径**：使用 4 条只读连接（`SQLITE_OPEN_READ_ONLY`）构成轻量读池，WAL 模式下读操作不阻塞写、写操作不阻塞读。

### 2.2 完整 SQLite DDL Schema（`migrations/0001_init.sql`）

```sql
CREATE TABLE IF NOT EXISTS schema_migrations (
  version INTEGER PRIMARY KEY,
  applied_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS app_meta (
  key TEXT PRIMARY KEY,
  value TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
-- 关键元信息键: embedding_model, embedding_dim, vault_root, schema_version

-- ==================== 1. 类 Obsidian 文档与双链 ====================
CREATE TABLE IF NOT EXISTS documents (
  path TEXT PRIMARY KEY,               -- 相对 Vault 根目录的规范化正斜杠路径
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
  target_raw TEXT NOT NULL,            -- 原始 [[Target]] 内容
  target_path TEXT,                    -- 已解析的目标相对路径；NULL 表示未创建幽灵链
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
  embedding_status TEXT NOT NULL DEFAULT 'pending' -- pending | ready | skipped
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

-- ==================== 2. 四层记忆与双时间轴主库 ====================
CREATE TABLE IF NOT EXISTS core_memory_blocks (
  slot TEXT PRIMARY KEY,               -- persona_identity | user_profile | active_boundaries | mental_model_digest
  content TEXT NOT NULL,
  max_chars INTEGER NOT NULL DEFAULT 1500,
  updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS persona_memories (
  rowid_key INTEGER PRIMARY KEY AUTOINCREMENT,
  id TEXT NOT NULL UNIQUE,             -- pmem_<ulid>
  dimension TEXT NOT NULL,             -- 01-profile-relations .. 05-psychology-patterns
  memory_role TEXT NOT NULL DEFAULT 'self', -- self | shared-bond | promise | boundary
  title TEXT NOT NULL,
  content TEXT NOT NULL,
  horizon TEXT NOT NULL DEFAULT 'long-term', -- session | phase | long-term
  status TEXT NOT NULL DEFAULT 'active', -- active | superseded | expired | forgotten
  confidence REAL NOT NULL DEFAULT 0.80,
  weight REAL NOT NULL DEFAULT 0.70,
  salience REAL NOT NULL DEFAULT 0.50,
  recall_count INTEGER NOT NULL DEFAULT 0,
  last_recalled_at TEXT,
  -- Graphiti 四时间戳双时间轴
  valid_at TEXT NOT NULL,              -- 现实生效时间
  invalid_at TEXT,                     -- 现实失效时间
  created_at TEXT NOT NULL,            -- 系统入库时间
  expired_at TEXT,                     -- 系统被新事实取代时间
  evolution_prev_id TEXT,
  evolution_reason TEXT,
  scene_id TEXT,                       -- 关联的 MemScene 主题聚类 ID
  source_refs_json TEXT NOT NULL DEFAULT '[]',
  tags_json TEXT NOT NULL DEFAULT '[]',
  fingerprint TEXT NOT NULL UNIQUE,
  embedding_status TEXT NOT NULL DEFAULT 'pending',
  updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_pmem_dim_status ON persona_memories(dimension, status);
CREATE INDEX IF NOT EXISTS idx_pmem_role ON persona_memories(memory_role, status);

CREATE VIRTUAL TABLE IF NOT EXISTS fts_persona_memories USING fts5(
  title,
  content,
  tags_json,
  content='persona_memories',
  content_rowid='rowid_key',
  tokenize='unicode61'
);

CREATE TABLE IF NOT EXISTS memory_scenes (
  id TEXT PRIMARY KEY,                 -- scene_<ulid>
  title TEXT NOT NULL,
  summary TEXT NOT NULL,
  dimension TEXT NOT NULL,
  member_count INTEGER NOT NULL DEFAULT 0,
  updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS memory_candidates (
  id TEXT PRIMARY KEY,                 -- cand_<ulid>
  dimension TEXT NOT NULL,
  memory_role TEXT NOT NULL DEFAULT 'self',
  title TEXT NOT NULL,
  content TEXT NOT NULL,
  horizon TEXT NOT NULL DEFAULT 'long-term',
  confidence REAL NOT NULL,
  salience REAL NOT NULL DEFAULT 0.50,
  source_refs_json TEXT NOT NULL DEFAULT '[]',
  suppression_hash TEXT NOT NULL,
  status TEXT NOT NULL DEFAULT 'pending', -- pending | promoted | rejected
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
  reason TEXT NOT NULL,                -- forgotten | rejected
  created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_tombstone_fp ON memory_tombstones(fingerprint);
CREATE INDEX IF NOT EXISTS idx_tombstone_supp ON memory_tombstones(suppression_hash);
CREATE INDEX IF NOT EXISTS idx_tombstone_norm ON memory_tombstones(normalized_content_hash);

-- ==================== 3. 伴侣状态机、伏笔与对话 ====================
CREATE TABLE IF NOT EXISTS companion_state (
  id INTEGER PRIMARY KEY CHECK (id = 1),
  relation_mode TEXT NOT NULL DEFAULT 'twin', -- twin | companion | intimate
  mood_valence REAL NOT NULL DEFAULT 0.15,    -- [-1.0, +1.0] 效价(低落 <-> 愉悦)
  mood_arousal REAL NOT NULL DEFAULT 0.25,    -- [0.0, 1.0] 唤醒度(平静 <-> 活跃)
  mood_label TEXT NOT NULL DEFAULT 'calm',
  mood_reason TEXT NOT NULL DEFAULT '',
  last_user_interaction_at TEXT,
  last_proactive_at TEXT,
  today_proactive_date TEXT,
  today_proactive_count INTEGER NOT NULL DEFAULT 0,
  updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS companion_open_loops (
  id TEXT PRIMARY KEY,
  topic TEXT NOT NULL,
  detail TEXT NOT NULL DEFAULT '',
  emotional_weight REAL NOT NULL DEFAULT 0.60,
  due_after TEXT NOT NULL,
  expires_at TEXT NOT NULL,
  source_ref TEXT,
  status TEXT NOT NULL DEFAULT 'open', -- open | followed_up | resolved | expired
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_loops_status_due ON companion_open_loops(status, due_after);

CREATE TABLE IF NOT EXISTS chat_sessions (
  id TEXT PRIMARY KEY,
  title TEXT NOT NULL,
  mode TEXT NOT NULL DEFAULT 'companion', -- companion | roundtable | proactive
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS chat_messages (
  id TEXT PRIMARY KEY,
  session_id TEXT NOT NULL REFERENCES chat_sessions(id) ON DELETE CASCADE,
  role TEXT NOT NULL,                  -- user | assistant | system
  bubbles_json TEXT NOT NULL,          -- JSON string[] (支持多气泡回放)
  inner_thought TEXT,                  -- 可选内心独白 OS
  citations_json TEXT NOT NULL DEFAULT '[]',
  origin TEXT NOT NULL DEFAULT 'dialogue', -- dialogue | roundtable | proactive
  created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_chat_msg_session ON chat_messages(session_id, created_at);

-- ==================== 4. PC 屏幕感知语义活动块与预算账本 ====================
CREATE TABLE IF NOT EXISTS screen_activity_blocks (
  rowid_key INTEGER PRIMARY KEY AUTOINCREMENT,
  id TEXT NOT NULL UNIQUE,
  date TEXT NOT NULL,                  -- YYYY-MM-DD
  start_at TEXT NOT NULL,
  end_at TEXT NOT NULL,
  duration_sec INTEGER NOT NULL,
  category TEXT NOT NULL,
  topic TEXT NOT NULL,
  summary TEXT NOT NULL,
  matched_doc_path TEXT,
  focus_score INTEGER NOT NULL,        -- 0..100
  stuck_signal INTEGER NOT NULL DEFAULT 0,
  stuck_hint TEXT,
  apps_json TEXT NOT NULL,
  keywords_json TEXT NOT NULL,
  analysis_mode TEXT NOT NULL,         -- vlm-grid | l0-text-fallback
  merged_batches INTEGER NOT NULL DEFAULT 1,
  embedding_status TEXT NOT NULL DEFAULT 'pending',
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_screen_blocks_date ON screen_activity_blocks(date, start_at);

CREATE VIRTUAL TABLE IF NOT EXISTS fts_screen_activities USING fts5(
  topic,
  summary,
  keywords_json,
  content='screen_activity_blocks',
  content_rowid='rowid_key',
  tokenize='unicode61'
);

CREATE TABLE IF NOT EXISTS daily_budget_ledger (
  date TEXT NOT NULL,
  bucket TEXT NOT NULL,                -- screen_vlm | proactive | rumination | embedding
  calls_used INTEGER NOT NULL DEFAULT 0,
  tokens_in INTEGER NOT NULL DEFAULT 0,
  tokens_out INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (date, bucket)
);
```

### 2.3 向量表维数动态管理协议（`sqlite-vec`）

由于不同 Embedding 模型维数不同（如 `nomic-embed-text` 为 768 维，`bge-m3` 为 1024 维，`text-embedding-3-small` 为 1536 维）：
- 向量虚拟表 `vec_doc_chunks`、`vec_persona_memories`、`vec_screen_activities` 在首次确认 Embedding 维数 `D` 后动态创建：
  ```sql
  CREATE VIRTUAL TABLE IF NOT EXISTS vec_persona_memories USING vec0(
    memory_rowid INTEGER PRIMARY KEY,
    embedding FLOAT[D] distance_metric=cosine
  );
  ```
- 若用户更换了不同维数的 Embedding 模型：
  1. 检测到 `new_dim != app_meta['embedding_dim']`；
  2. 弹出轻量提示：“检测到 Embedding 模型维数变更，正在后台重建本地向量索引（原文与记忆零丢失）”；
  3. `DROP TABLE vec_*` → 用新维数 `CREATE VIRTUAL TABLE` → 将所有 `embedding_status` 置为 `pending` 由后台低优先级队列分批补算，期间检索无缝回退至 `FTS5 BM25`。

---

## 3. Rust 核心 Crate 接口与算法详细设计

### 3.1 `ambra-core`：统一错误模型与配置契约

```rust
#[derive(Debug, thiserror::Error, serde::Serialize)]
#[serde(tag = "code", content = "message")]
pub enum AmbraError {
    #[error("Vault path invalid or inaccessible: {0}")]
    VaultIo(String),
    #[error("Path traversal rejected: {0}")]
    PathSecurityViolation(String),
    #[error("Database error: {0}")]
    Database(String),
    #[error("AI provider request failed: {0}")]
    AiProvider(String),
    #[error("Daily budget exceeded for bucket: {0}")]
    BudgetExceeded(String),
    #[error("Screen sense requires explicit user consent before enabling")]
    ScreenSenseConsentRequired,
    #[error("Screen capture unavailable on current platform: {0}")]
    ScreenCaptureUnavailable(String),
    #[error("Invalid input: {0}")]
    Validation(String),
}
```
- **路径防穿越守卫**：所有来自前端的文件操作必须经过 `resolve_safe_vault_path(vault_root, rel_path)` 规范化并验证 `canonical_target.starts_with(canonical_vault)`，严禁读写 Vault 外任意路径。

### 3.2 `ambra-vault`：文档管理、双链重写与分块算法

- **核心接口**：
  - `list_tree() -> Result<Vec<VaultNode>, AmbraError>`
  - `read_document(rel_path) -> Result<DocumentDetail, AmbraError>`
  - `write_document(rel_path, content) -> Result<WriteReceipt, AmbraError>`（原子写入：写 `.tmp` 后 `rename`，防止断电损坏笔记）
  - `rename_document(old_path, new_path, update_backlinks: bool) -> Result<RenameReceipt, AmbraError>`
    - 当 `update_backlinks == true`：查询 `doc_links WHERE target_path = old_path`，逐个使用精准位置替换把 `[[OldTitle]]` / `[[OldTitle|Alias]]` 更新为新名称，并在一次事务中更新索引。
- **标题级语义分块算法（Heading-Aware Chunking）**：
  - 解析 YAML Frontmatter（识别 `ai_processing: false`、`privacy: sensitive` 或 `#private/#绝密` 标签 → `ai_excluded = 1`）；
  - 按 `# / ## / ###` 标题层级切片，单块目标长度 `300–600` 字，超过 `800` 字按段落边界切分并保留 `80` 字重叠窗口（Overlap），每块继承完整标题面包屑（如 `架构设计 > 存储方案`），极大提升检索精度。
- **`notify` 实时监听防抖**：内部维护 `HashMap<PathBuf, Instant>`，同一文件 `300ms` 内的连续编辑合并为 1 次索引任务，且自动忽略 `.git/`、`.obsidian/`、`.ambra/` 与临时 `.tmp` 文件。

### 3.3 `ambra-memory`：混合召回与沉淀演化算法

- **混合召回算法（`recall_hybrid`）**：
  1. 若已配置 Embedding 且 `vec_*` 就绪，并行查 `vec_persona_memories` Top-20 与 `fts_persona_memories` Top-20；否则仅查 `fts_persona_memories` Top-20；
  2. 执行 RRF 融合（平滑常数 $k = 60$）：
     $$\text{RRF}(d) = \sum_{r \in \{\text{vec}, \text{fts}\}} \frac{1}{k + \text{rank}_r(d)}$$
  3. 过滤掉 `status == 'forgotten'` 及（非历史查询时的）`invalid_at IS NOT NULL`；
  4. 叠加 ACT-R 激活系数与 `memory_role == 'boundary'` 加权（`+0.35`）；
  5. 返回 Top-K（默认 8 条），并异步投递 `IncrementRecallStats(ids)` 到写队列更新 `recall_count` 和 `last_recalled_at`。
- **L2 沉淀与冲突裁决管道（`ConsolidationPipeline`）**：
  - 输入：对话轮次 / 日记增量 / 屏幕多日模式；
  - 经过墓碑表精确/标准化哈希匹配拦截；
  - 检索同维度 Top-5 活跃记忆，使用轻量 LLM 判定 `ADD | REINFORCE | SUPERSEDE(prev_id) | STAGE_L2 | SKIP`；
  - 所有 `05-psychology-patterns`（心理模式）与置信度 `< 0.85` 的条目**强制走 `STAGE_L2`** 供用户审核，绝不静默定义用户性格。

### 3.4 `ambra-vision`：PC 端屏幕感知引擎详细设计

#### A. 虚拟副屏过滤与 L0 轮询器（`WindowPoller`）
- 专门针对 Windows 上常见远控软件虚拟显示器驱动（如 `GameViewer Virtual Display Adapter`、`OrayIddDriver`）：
  - 在 `xcap::Monitor::all()` 中过滤掉 `width == 0 || height == 0` 或非当前焦点窗口所在坐标矩形的显示器，只锁定包含活动窗口中心点 `(x + w/2, y + h/2)` 的真实物理显示器；
  - 调用 Win32 `GetLastInputInfo` 计算 `idle_sec`，若 `idle_sec >= 120` 自动标记为 `AFK`，停止 L1 抓帧。

#### B. 双指标帧变化检测算法（`FrameDiffer`）
为避免静态页面或光标闪烁引起误抓，采用 **dHash + 16-bin 灰度直方图差** 联合判定：
1. **64-bit dHash**：将捕获图像在内存缩小为 `9×8` 灰度图，比较每行相邻像素亮度 `p[x] > p[x+1]` 生成 64 位整数；计算与上一入队帧的汉明距离 `hamming_dist = (hash_cur ^ hash_prev).count_ones()`；
2. **16-bin 灰度直方图 L1 距离**：统计缩小后图像（`160×90`）的 16 阶归一化亮度分布差 `hist_diff = 0.5 * Σ |h_cur[i] - h_prev[i]|`；
3. **判定规则**：仅当 `hamming_dist > 5 || hist_diff > 0.035` 时认为画面发生实质变化，否则在内存中直接丢弃（0 磁盘写）。

#### C. 2×2 网格拼图合成器（`GridComposer`）
- 一个 15 分钟批次内若有 $N$ 张入队帧（$N \ge 1$）：
  - 若 $N = 1$：直接使用单帧缩放至 `<= 1280×720`；
  - 若 $N \in [2, 4]$：按时间顺序均匀排列为 `2×2` 网格（每格 `640×360`，总尺寸 `1280×720`），每格左上角叠加极简半透明时间戳标签（`HH:MM`），编码为 JPEG quality 68（体积约 `85–130 KB`）；
  - 若 $N > 4$：固定保留首帧 + 尾帧 + 中间变化幅度最大的 2 帧，再合成 2×2 拼图。

#### D. 缓存管理器与清扫器（`ScreenCacheManager`）
- 路径硬校验：启动时验证 `cache_dir` **绝不是** `vault_root` 的子目录或祖先目录，否则拒绝启动并返回 `PathSecurityViolation`；
- 原子清理：L2 落盘 `screen_activity_blocks` 事务提交成功后，若 `storage_mode == BurnAfterAnalysis`，立即删除本批全部 `staging/` 帧与拼图；
- 周期清扫（每 30 分钟 & 应用启动时）：
  - `staging/` 中超过 `2 小时` 未消费的文件强制删除；
  - `ring/` 中超过 `retention_hours` 的文件强制删除，若总字节仍 `> max_cache_mb * 1024 * 1024`，按 `mtime` 从旧到新 FIFO 删除直至低于 `90%` 水位线；
- 实时统计：暴露 `get_cache_stats() -> { bytes_used, file_count, max_bytes }` 供设置页仪表盘展示。

### 3.5 `ambra-companion`：情绪状态机、多气泡与主动心跳

#### A. 情绪平滑漂移与自然回归公式
- 维护二维连续状态 `(valence ∈ [-1, 1], arousal ∈ [0, 1])`，中性温和基线为 `(0.15, 0.25)`；
- 每次对话后根据本轮识别的情绪增量 `(Δv, Δa)` 平滑更新（阻尼系数 `0.35`，避免剧烈精分跳变）；
- 每次心跳评估时按距上次互动小时数 $\Delta t$ 指数回归基线：
  $$v(t) = v_{\text{base}} + (v_0 - v_{\text{base}}) \cdot e^{-0.15 \cdot \Delta t}$$

#### B. 主动心跳决策状态机（`ProactivePulseEngine`）
```mermaid
stateDiagram-v2
    [*] --> Idle
    Idle --> Evaluating: 15分钟定时器触发 (0 Token)
    Evaluating --> Suppressed: 开关关闭 / 勿扰时段 / 冷却未满 / 今日上限已满
    Evaluating --> FlowProtected: 最近20分钟屏幕专注分>=75且无卡点
    Evaluating --> Scoring: 护栏全部放行
    Scoring --> Idle: 触发总分 < 0.55
    Scoring --> Generating: 触发总分 >= 0.55 且预算未满
    Generating --> Dispatched: 轻模型生成1-2句关心 -> 写入消息表 + emit气泡 + 可选托盘通知
    Suppressed --> Idle
    FlowProtected --> Idle
    Dispatched --> Idle
```

#### C. 气泡切片与打断协议
- 后端返回 `AssistantTurnPayload { turn_id, inner_thought, bubbles: Vec<String>, mood_label, citations }`；
- 前端 `BubbleDispatcher` 按顺序逐条插入消息流：第 $i$ 条气泡等待 `clamp(500 + bubbles[i].length * 35, 600, 1800)ms` 并显示轻量“对方正在思考/输入...”微光指示；
- 若用户在派发中途点击发送新消息，前端立刻取消剩余延时定时器并将已展示的气泡固定，把未展示气泡标记为 `interrupted` 告知下一轮上下文。

---

## 4. Tauri 2 IPC 完整接口契约

### 4.1 Commands（Frontend `invoke` → Rust）

| 分域 | Command 名称 | 入参摘要 | 返回 DTO |
| :--- | :--- | :--- | :--- |
| **Vault 文档** | `vault_open_or_create` | `{ path: string, createIfMissing: boolean }` | `VaultInfo` |
| | `vault_get_tree` | `{}` | `VaultNode[]` |
| | `vault_read_doc` | `{ path: string }` | `DocumentDetail`（正文+Frontmatter+反向链接） |
| | `vault_write_doc` | `{ path: string, content: string }` | `WriteReceipt` |
| | `vault_create_doc` / `vault_delete_doc` | `{ path: string }` | `void` |
| | `vault_rename_doc` | `{ oldPath, newPath, updateBacklinks }` | `RenameReceipt` |
| | `vault_search_hybrid` | `{ query, limit, mode: "hybrid" \| "fts" \| "vector" }` | `SearchHit[]` |
| | `vault_get_graph` | `{ centerPath?: string, depth?: number }` | `{ nodes, edges }` |
| **记忆系统** | `memory_list` | `{ dimension?, status?, role?, query? }` | `PersonaMemoryDto[]` |
| | `memory_list_candidates` | `{ status?: "pending" \| "all" }` | `MemoryCandidateDto[]` |
| | `memory_promote_candidate` | `{ id, edits? }` | `PersonaMemoryDto` |
| | `memory_reject_candidate` | `{ id }` | `void`（同步写入墓碑） |
| | `memory_forget` | `{ id }` | `void`（标 `forgotten` + 写墓碑 + 删向量） |
| | `memory_get_mental_model` | `{}` | `{ markdown, updatedAt }` |
| | `memory_export_overview_md` | `{}` | `{ exportedPath }` |
| **陪伴与议会** | `chat_list_sessions` / `chat_get_messages` | `{ sessionId }` | `ChatSession[]` / `ChatMessageDto[]` |
| | `chat_send_message` | `{ sessionId, text, mode: "auto" \| "roundtable" }` | `{ turnId }`（流式通过 Event 回传） |
| | `chat_cancel_turn` | `{ turnId }` | `void` |
| | `companion_get_state` / `companion_set_mode` | `{ relationMode }` | `CompanionStateDto` |
| | `companion_resolve_loop` | `{ loopId, status }` | `void` |
| **屏幕感知** | `screen_get_status` | `{}` | `ScreenSenseStatusDto`（状态/缓存字节/今日预算） |
| | `screen_enable_with_consent` | `{ consentVersion: number }` | `ScreenSenseStatusDto` |
| | `screen_disable` / `screen_pause` | `{ minutes?: number }` | `ScreenSenseStatusDto` |
| | `screen_get_timeline` | `{ date: string }` | `ScreenActivityBlockDto[]` |
| | `screen_delete_block` / `screen_purge_today` | `{ id? }` | `ScreenCacheStatsDto` |
| | `screen_generate_daily_draft` | `{ date: string }` | `{ markdown, suggestedPath }` |
| **系统与模型** | `settings_get` / `settings_update` | `Partial<AppConfig>` | `AppConfig` |
| | `ai_set_secret` / `ai_test_connection` | `{ slot, apiKey? }` | `{ ok, latencyMs, models? }` |
| | `ai_detect_local_ollama` | `{ baseUrl?: string }` | `{ running, models: OllamaModelInfo[] }` |

### 4.2 Events（Rust `emit` → Frontend `listen`）

| Event 名称 | Payload | 用途 |
| :--- | :--- | :--- |
| `vault:index-updated` | `{ changedPaths, removedPaths }` | 热刷新文件树、反向链接、大纲与搜索 |
| `chat:turn-delta` | `{ turnId, delta, phase: "thinking" \| "roundtable" \| "reply" }` | 流式渲染与圆桌各角色实时进度 |
| `chat:turn-complete` | `AssistantTurnPayload` | 触发前端多气泡节奏派发 |
| `companion:proactive-message` | `{ sessionId, message, reason }` | 推送后台主动关怀气泡 |
| `screen:status-changed` | `ScreenSenseStatusDto` | 刷新顶栏与设置页呼吸灯、缓存占用、剩余预算 |
| `screen:block-recorded` | `ScreenActivityBlockDto` | 实时更新今日活动时间轴 |
| `memory:candidates-updated` | `{ pendingCount }` | 刷新记忆角标红点 |

---

## 5. 前端 UI 与 CodeMirror 6 编辑器设计

### 5.1 三栏 Luminous Glass 工作台布局
- **左翼（可折叠，240px）**：工作区文件树 / 全局搜索 / 五维记忆入口 / 今日时间轴入口 / 设置入口，底部常驻 **PC 屏幕感知状态胶囊（仅手动开启后亮起柔和微光）**；
- **中央舞台（自适应主区域）**：多标签页 CodeMirror 6 编辑器（Live Preview / 源码 / 阅读切换），或切换为「今日时间轴」「记忆图谱」「知识关系图谱」视图；
- **右侧陪伴与分身舱（可展开/收折至微光呼吸球，340px）**：顶部显示当前关系模式与情绪氛围微光球，中部为多气泡自然聊天流与可展开的内心独白/圆桌卡片，底部支持文字、引用当前笔记上下文与快捷触发内在议会。

### 5.2 CodeMirror 6 Live Preview 核心机制
- 借助 `@codemirror/lang-markdown` 的 Lezer AST 语法树，编写 `StateField<DecorationSet>`：
  - 遍历视口可见行范围（`view.visibleRanges`，确保万行长文不卡顿）；
  - 若当前选区光标（`selection.ranges`）与某语法节点（如 `HeaderMark` `# `、`EmphasisMark` `**`、`Link`、`Wikilink`）所在行重叠 → **保留原始 Markdown 符号**供直接编辑；
  - 光标离开该行 → 使用 `Decoration.replace({})` 隐藏标记符并施加排版样式类，或用 `WidgetType` 渲染可点击任务复选框、行内图片与 `[[双链]]` 胶囊。

---

## 6. 软件工程、测试覆盖率与 PR 拆分规范

### 6.1 测试金字塔与 ≥ 80% 覆盖率策略
- **Rust 单元测试（Mock Trait 零网络零真屏）**：
  - `ambra-ai` 提供 `MockAiClient`、`ambra-vision` 提供 `MockScreenSource`（注入合成测试位图与模拟窗口序列）、`ambra-db` 使用 `:memory:` 或 `tempfile::tempdir()`；
  - 重点强制覆盖路径：路径穿越拦截、双链重命名转义、墓碑防回流、双时间轴冲突软失效、dHash 静止去重、三层隐私抓前拦截、阅后即焚与环形配额清扫、主动心跳 5 道护栏矩阵。
- **前端测试（Vitest + Testing Library）**：
  - CodeMirror 6 Live Preview 装饰器与双链补全解析单测；
  - 多气泡派发器与用户抢先打断取消单测；
  - 首次引导与屏幕感知知情同意门禁单测；
  - 配置 `vitest.config.ts` 覆盖率阈值 `lines: 80, functions: 80, branches: 75`。

### 6.2 按大厂 Git 规范拆分的 PR 实施节奏（严控单 PR ≤ 500–800 行）
1. **`docs/architecture-and-design`**：提交《架构设计方案》与《详细程序设计文档》；
2. **`chore/m1-tauri-workspace-scaffold`**：初始化 Tauri 2 + React + Vite + Cargo Workspace 骨架与 NSIS 配置；
3. **`feature/m1-embedded-sqlite-vec-db`**：落地 `ambra-core` + `ambra-db`（WAL + `sqlite-vec` + FTS5 + `DbWriteActor` + 单元测试）；
4. **`feature/m1-vault-engine-and-watcher`**：落地 `ambra-vault`（CRUD、双链解析/改写、分块、`notify` 监听 + 单元测试）；
5. **`feature/m1-cm6-obsidian-editor`**：落地前端三栏工作台、CodeMirror 6 Live Preview / Wikilinks / 全局搜索与首版 `.exe` 打包验证；
6. **`feature/m2-vector-memory-and-evolution`** → **`feature/m3-companion-and-proactive`** → **`feature/m4-desktop-screen-sense`** → **`feature/m5-polish-and-release`**，每项拆分为小粒度 Feature Branch，严格走 Commitlint + Pre-commit + CI 门禁合并至 `main` 并打 SemVer Tag 发布 `.exe`。
