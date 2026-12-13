# Ambra（琥珀）详细架构设计方案（Architecture Design Document）

- **文档版本**：`v1.0.0`
- **适用阶段**：`M1` – `M5`（开源桌面客户端首版至完整体）
- **目标形态**：独立开源本地优先桌面客户端（Windows 一键 `.exe` 安装包，架构原生支持 macOS / Linux）
- **技术底座**：`Tauri 2 (Rust Workspace)` + `React 19 / TypeScript / CodeMirror 6` + `SQLite (rusqlite bundled + sqlite-vec + FTS5)`

---

## 1. 产品愿景与核心架构原则

Ambra（琥珀）解决的是当前个人知识库工具与 AI 伴侣之间的根本割裂：
- 传统笔记软件（如 Obsidian）拥有极佳的本地文档主权，但对普通用户配置门槛高、关窗即失活、缺乏真正的跨应用情境感知与有温度的长期陪伴；
- 传统 AI 伴侣/聊天应用虽然具备一定互动感，但数据锁在云端、记忆浅薄易遗忘、缺乏真实的个人知识上下文，无法知道用户现实中到底在做什么。

因此，Ambra 确立 **6 条不可违背的架构公理（Architectural Axioms）**：

1. **文档主权与零锁定（Local Markdown SSOT）**：用户的所有笔记、日记、项目文档均以纯本地标准 `.md` 文件保存在用户自选目录，**100% 兼容直接打开现有 Obsidian Vault**；随时可用外部编辑器读写，零厂商锁定。
2. **认知沉淀单文件内嵌化（Embedded Cognitive DB）**：记忆、分块向量、关系演化、情绪伏笔与屏幕语义活动沉淀在单个嵌入式 `SQLite + sqlite-vec + FTS5` 数据库中，静态编入 `.exe`，**终端用户零外部依赖（不装 Docker / Python / 外置数据库）**。
3. **后台能力与 UI 彻底解耦（Daemon-First Core）**：文件监听、向量沉淀、屏幕感知、主动陪伴心跳全部驻留在 **Rust 后端**；窗口关闭缩小至系统托盘后，核心感知与定时任务仍低功耗稳定运行。
4. **隐私最小暴露与默认关闭（Privacy by Default）**：PC 端屏幕感知出厂默认 `false`；必须经知情同意弹窗手动开启；敏感应用/标题/私密笔记在**截屏之前**即拦截；截屏临时帧**严禁进入文档 Vault**，默认阅后即焚。
5. **双模模型与预算硬封顶（Dual-Mode AI & Bounded Cost）**：同时一等支持 **云端 API（BYOK）** 与 **本机离线 Ollama**；所有后台自动任务（屏幕 VLM、主动心跳、夜间反刍）均受每日预算账本硬封顶，超额或断网时优雅降级为确定性本地逻辑。
6. **大众零门槛安装（One-Click Distribution）**：Windows 产物为免管理员 UAC 弹窗的中文/英文 NSIS 一键安装程序（`Ambra_x.x.x_x64-setup.exe`，体积极小 `~15–25 MB`），双击即装即用。

---

## 2. 标杆开源项目深度对标与架构吸收矩阵

在确定 Ambra 架构前，我们系统调研并拆解了 4 个领域共 10+ 开源代表项目的内部架构设计及实战踩坑教训：

| 领域 | 标杆开源项目 | 核心机制与实战教训 | Ambra 的吸收与演进设计 |
| :--- | :--- | :--- | :--- |
| **桌面屏幕感知与存储** | **Screenpipe** (`screenpipe/screenpipe`) | • Rust Cargo Workspace 拆包（`vision`/`db`/`server`）解耦清晰；<br>• 采用 **Histogram Diff + SSIM** 双指标帧差分跳过静态屏幕；<br>• 抓前窗口/应用隐私过滤；SQLite WAL 本地汇总。 | • 借鉴其 Rust Workspace 拆包与双指标变化检测（**64-bit dHash + 16-bin 灰度直方图差**）；<br>• 改进：Screenpipe 长期存录屏和全量 OCR 易占数十 GB，Ambra 引入 **阅后即焚 + 15 分钟微批次拼图**，磁盘常驻压至 `< 20 MB`。 |
| **语义活动时间轴** | **Dayflow** (`JerryZLiu/Dayflow`) / **MineContext** (`volcengine/MineContext`) | • Dayflow 按 **15 分钟微批次** 将屏幕序列合成结构化 Timeline Card，并设 3 天自动清理；<br>• MineContext 采用协程并发解析 + 多源上下文融合 + 语义合并。 | • 吸收 **15 分钟微批次 + 连续同主题语义合并**；<br>• 升级：将最多 4 张去重代表帧合成 **1 张 `1280×720` 带时间戳 2×2 网格拼图**，把 VLM 图片成本压低 75%，同时注入活跃笔记/项目标题先验，让模型真正看懂“用户在推进什么事”。 |
| **长期记忆写/读范式** | **Mem0 v3+** (`mem0ai/mem0`) / **Graphiti** (`getzep/graphiti`) | • **关键教训**：Mem0 早期写路径破坏性 `UPDATE/DELETE` 会导致幻觉误删与高延迟，v3+ 转向 **Append-Only + 哈希去重 + 读路径多信号融合**；<br>• Graphiti 采用 **四时间戳双时间轴边**（`valid_at`/`invalid_at` + `created_at`/`expired_at`）无损记录事实演化。 | • 融合二者优点：采用 **Append-Only 记忆追加 + Graphiti 四时间戳软失效（标 `superseded` 而不物理删除）+ 用户显式遗忘墓碑账本（防回流“诈尸”）**；<br>• 读路径结合 `sqlite-vec` + `FTS5 BM25` + `RRF` + `双时间轴有效性` + `ACT-R 激活衰减`。 |
| **分层记忆与心智模型** | **Letta** (`letta-ai/letta`) / **EverMemOS** (`EverMind-AI/EverMemOS`) / **Hindsight** (`hindsightai/hindsight`) | • Letta：Core 常驻块 + Recall + Archival 分页内存；<br>• EverMemOS：`MemCell`（含 Foresight 时效信号）→ `MemScene` 主题聚类；<br>• Hindsight：四网络分离 + 预计算可重写 **Mental Model** 心智页。 | • 落地 Ambra **四层记忆体系**：`L0 Core Memory Blocks`（常驻 Prompt）→ `L1 Episodic Stream / MemCell`（含伏笔时效）→ `L2 Candidate Pool / MemScene`（待确认沉淀池）→ `L3 五维向量主库 + 预计算心智模型页`（可同步导出只读 `Self-Overview.md`）。 |
| **活人感与主动陪伴** | **MaiBot** (`Mai-with-u/MaiBot`) / **MochiBot** / **PALabs AI_friend** / **AstrBot** | • 周期 **Heartbeat** 打破“你问我答”被动模式；<br>• 情绪状态机（平滑漂移 + 衰减归位）；<br>• 内心独白（OS）与外发话术解耦；<br>• 长回复 **Split Message 多气泡切片** + 防抖聚合输入；<br>• 共同记忆/小本本/约定追踪。 | • 提炼 `CompanionStateEngine`（Valence-Arousal 轻情绪基调 + `open_loops` 开放伏笔 + `twin/companion/intimate` 三档模式）、`HumanCadence`（输入防抖聚合 + 内心独白分离 + 多气泡自然节奏 + 中途打断）与 `ProactivePulseEngine`（结合 PC 屏幕感知实现 **心流期强制静音、卡点/熬夜低打扰关怀**）。 |
| **类 Obsidian 编辑器** | **CodeMirror 6** / `@atomic-editor/editor` | • 以 Lezer AST + `ViewPlugin` / `Decoration.replace` 实现“光标行显源码、离行即渲染”的无损 Live Preview；<br>• 原始 Markdown 始终为唯一事实源。 | • 直接基于 CodeMirror 6 构建模块化扩展栈（Live Preview、Wikilink 补全与点击、Task Checkbox 交互、YAML Frontmatter 折叠、Callout 渲染），并由 Rust `notify` + `doc_links` 表驱动重命名双链自动更新。 |

---

## 3. 总体分层架构与 Cargo Workspace 拓扑

### 3.1 C4 容器与模块分层图

```mermaid
flowchart TB
    subgraph UI["Presentation Layer (React 19 + TypeScript + Vite)"]
        direction LR
        U1["Vault Workspace & CM6 Live Preview"]
        U2["Companion Cabin & Inner Roundtable"]
        U3["Memory Explorer & Timeline View"]
        U4["Settings, Privacy & Budget Console"]
    end

    subgraph IPC["Application Boundary (Tauri 2 IPC)"]
        TCMD["Typed Commands (invoke) + Streaming Events (emit) + Tray / Global Shortcut"]
    end

    subgraph Domain["Rust Workspace Core (Zero Tauri UI Dependency — Independently Testable)"]
        direction TB
        subgraph Orch["Orchestration & Agency Crates"]
            C_MEM["ambra-memory\n四层记忆 / 双时间轴 / ACT-R / 心智模型"]
            C_CMP["ambra-companion\n伴侣状态机 / 伏笔 / 主动心跳 / 内在议会 / 多气泡节奏"]
            C_VIS["ambra-vision\nL0窗口/AFK / 隐私拦截 / xcap+dHash / 2x2拼图 / 缓存治理"]
        end

        subgraph Infra["Foundation & Storage Crates"]
            C_VLT["ambra-vault\nMarkdown CRUD / notify监听 / 双链改写 / 标题分块"]
            C_DB["ambra-db\nSQLite WAL / sqlite-vec / FTS5 / 单写者队列 / 迁移器"]
            C_AI["ambra-ai\nLLM/VLM/Embedding 双模客户端(云端+Ollama) / 每日预算账本"]
            C_CORE["ambra-core\n领域类型 / 统一错误码 AmbraError / 配置模型 / 隐私正则"]
        end
    end

    subgraph OS["Local Persistence & OS Resources"]
        S1[("用户文档库 Vault\n*.md 纯文本")]
        S2[("应用认知库\n%APPDATA%/Ambra/memory.db")]
        S3[("屏幕临时缓存\n%LOCALAPPDATA%/Ambra/screen-cache/")]
        S4["OS Native APIs\nWin32 / macOS / Keyring / Tray / Localhost Bridge"]
    end

    UI <--> IPC <--> Orch
    IPC <--> Infra
    C_MEM --> C_DB & C_AI & C_CORE
    C_CMP --> C_MEM & C_DB & C_AI & C_CORE
    C_VIS --> C_DB & C_AI & C_VLT & C_CORE
    C_VLT --> C_DB & C_CORE
    C_DB --> C_CORE
    C_AI --> C_CORE

    C_VLT <--> S1
    C_DB <--> S2
    C_VIS <--> S3
    C_VIS <--> S4
    IPC <--> S4
```

### 3.2 模块单向依赖规则（严禁循环依赖）

为了保证单元测试覆盖率 ≥ 80%、增量编译迅速且架构不腐化，强制执行以下依赖层级：

1. **Layer 0 (`ambra-core`)**：仅依赖 `serde`、`chrono`、`thiserror`、`regex`、`sha2`、`uuid`；定义全系统 DTO、错误枚举、配置结构与纯函数校验规则。**零 I/O、零异步运行时耦合**。
2. **Layer 1 (`ambra-db`, `ambra-vault`, `ambra-ai`)**：仅可依赖 `ambra-core`；彼此之间**不直接循环依赖**（由上层编排或通过 `ambra-core` 定义的 Trait 注入）。
3. **Layer 2 (`ambra-memory`, `ambra-vision`, `ambra-companion`)**：依赖 Layer 0 与 Layer 1；`ambra-companion` 可通过只读 Trait（`ScreenStateReader`）读取 `ambra-vision` 产出的专注/卡点状态，但 `ambra-vision` **禁止反向依赖** `ambra-companion`。
4. **Layer 3 (`src-tauri`)**：极薄的宿主壳层，负责组装依赖容器（`AppState`）、注册 Tauri Command、托管 Tokio 后台任务（`notify` 监听、屏幕管线、15 分钟心跳）、托盘菜单与原生系统通知。

---

## 4. 双存储引擎架构与一致性协议

Ambra 严格区分三块物理存储区域，**从物理路径层面杜绝数据污染、同步冲突与爆盘**：

| 存储域 | 默认物理路径（Windows） | 数据内容 | 一致性与生命周期策略 |
| :--- | :--- | :--- | :--- |
| **1. 用户文档工作区（Vault）** | 用户自选路径（默认 `%USERPROFILE%\Documents\AmbraVault\` 或已有 Obsidian Vault） | 纯标准 `.md` 文档、用户附件、可选的只读镜像 `Ambra/Self-Overview.md` | **绝对事实源（SSOT）**；由 Rust `notify` 监听所有内外变更，300ms 防抖做增量内容哈希比对（仅变更文件重分块、重嵌入）。 |
| **2. 嵌入式认知向量库** | `%APPDATA%\Ambra\vaults\<vault_id>\memory.db` | 文档索引与分块向量、五维人格记忆与双时间轴演化链、L2 候选池、墓碑账本、伴侣状态机、开放伏笔、屏幕语义活动块、对话历史、每日预算账本 | `PRAGMA journal_mode=WAL; synchronous=NORMAL; busy_timeout=5000;`；**所有写操作经过 `DbWriteActor` 单写者通道串行执行**，读操作使用连接池并发，彻底根治 `SQLITE_BUSY`。 |
| **3. 屏幕感知临时缓存** | `%LOCALAPPDATA%\Ambra\screen-cache\<vault_id>\` | L1 瞬时压缩帧（`staging/`）及可选 `ring-buffer` 2×2 拼图（`ring/`） | **物理隔离于 Vault 之外**；默认 `burn-after-analysis` 分析完立刻 `remove_file`；启动与每 30 分钟运行 `CacheSweeper` 强制清扫过期与超配额文件。 |

### 密钥安全存储约定
- 用户的云端 API Key（主对话 / 视觉 VLM / Embedding）**绝不以明文存入 `config.json` 或 `memory.db`**；
- 统一通过 OS 原生凭据库（Rust `keyring` crate → Windows Credential Manager / macOS Keychain / Linux Secret Service）加密保管，仅在内存中按需读取。

---

## 5. 五大核心业务端到端数据流

### 5.1 类 Obsidian 文档编辑与增量双索引流

```mermaid
sequenceDiagram
    participant User as 用户 (CM6 编辑器 / 外部编辑器)
    participant FS as 本地磁盘 (.md)
    participant Watch as ambra-vault (notify + 300ms Debounce)
    participant DB as ambra-db (SQLite WAL)
    participant Emb as ambra-ai (Embedding 队列)

    User->>FS: 编辑保存 Note.md (或重命名)
    FS-->>Watch: FileModified / FileRenamed 事件
    Watch->>Watch: 计算 SHA-256，若与 documents.content_hash 一致则跳过
    Watch->>Watch: 解析 YAML Frontmatter / ai_excluded / [[wikilinks]] / #tags / 标题级 Chunk
    Watch->>DB: 事务更新 documents + doc_links + doc_chunks + fts_doc_chunks
    DB-->>User: emit("vault:index-updated") 更新反向链接与搜索结果
    alt ai_excluded == 0 且已配置 Embedding
        Watch->>Emb: 仅将 content_hash 变化的 chunk 推入低优先级异步向量队列
        Emb->>DB: 写入 vec_doc_chunks (若离线则记 pending，恢复后补算)
    end
```

### 5.2 四层记忆沉淀与读路径多信号召回流

1. **L0 Core Memory Blocks（常驻工作记忆）**：每次构建主对话 Prompt 时，从 `core_memory_blocks` 零延迟注入总计 `<= 1200 tokens` 的四个固定槽位：
   - `persona_identity`（当前关系模式与性格内核）；
   - `user_profile`（稳定身份、核心目标、关键关系）；
   - `active_boundaries`（用户显式雷区与反感点，强制置顶）；
   - `mental_model_digest`（Hindsight 式预计算心智快照）。
2. **读路径多信号混合召回（Read-Path Fusion）**：
   - 给定用户当前问题与近期 3 轮对话，并行触发：
     - **信号 A（稠密向量）**：`vec_persona_memories` & `vec_doc_chunks` & `vec_screen_activities` Cosine Top-20；
     - **信号 B（稀疏词法）**：`FTS5 BM25` Top-20（保障专有名词、项目代号、代码标识符 100% 精准命中）；
     - **信号 C（双时间轴过滤）**：默认仅保留 `status = 'active'` 且 `invalid_at IS NULL AND expired_at IS NULL` 的现行记忆（当问题包含“以前/曾经/去年”等历史意图词时，自动放宽检索 `superseded` 历史节点并附带时间跨度标签！）。
   - 经 **RRF（Reciprocal Rank Fusion）** 融合后，叠加 **ACT-R 激活分**：
     $$\text{Score}(m) = \text{RRF}(m) \cdot \left(0.50 + 0.25 \cdot w_m + 0.15 \cdot s_m + 0.10 \cdot \frac{\ln(1 + c_m)}{1 + \lambda \cdot \Delta t_{\text{days}}}\right)$$
     其中 $w_m$ 为置信/重要度权重，$s_m$ 为情绪显著度，$c_m$ 为历史引用频次，$\Delta t_{\text{days}}$ 为距上次被唤起天数。
3. **写路径 Append-Only + 软失效演化（Write-Path Consolidation）**：
   - 对话空闲 `10 分钟` 或夜间静默反刍时，抽取原子 `MemCell` 候选项；
   - **第一步墓碑检查**：若 `normalized_content_hash` 或 `suppression_hash` 命中 `memory_tombstones`，静默丢弃（永不诈尸）；
   - **第二步语义冲突探测**：在同维度检索向量相似度 `>= 0.82` 的现行记忆：
     - 语义重复 → 仅强化旧记忆的 `weight`/`salience` 与 `source_refs`（NOOP 强化）；
     - 事实变更/演化 → **Append 新记忆**，并给旧记忆打上 `status = 'superseded'`, `invalid_at = now`, `expired_at = now`，建立 `evolution_prev_id` 链表；
     - 高风险/心理模式类或置信度 `< 0.85` → 进入 **L2 `memory_candidates` 候选池**，等待用户在记忆面板一键确认/编辑/拒绝（拒绝则写入 `memory_tombstones`）。

### 5.3 PC 端四级屏幕感知与阅后即焚流水线

```mermaid
sequenceDiagram
    participant OS as Windows/macOS 前台窗口
    participant L0 as L0 WindowPoller (每 3~5s)
    participant Priv as ScreenPrivacyFilter
    participant L1 as L1 xcap + dHash/HistDiff
    participant Cache as ScreenCacheManager (%LOCALAPPDATA%)
    participant L2 as L2 ScreenBatchAnalyzer (每 15min)
    participant DB as ambra-db (memory.db)

    loop 每 4 秒 (仅当 enabled=true 且未暂停)
        L0->>OS: active-win-pos-rs + GetLastInputInfo
        OS-->>L0: app, title, idle_sec, is_fullscreen
        L0->>Priv: check(app, title, active_ambra_doc)
        alt 命中黑名单 / 敏感笔记 / AFK>=120s / 全屏游戏
            Priv-->>L0: BLOCKED (不记敏感标题，不截屏)
        else 放行且(切窗停留>=15s 或 同窗活跃满90s)
            L0->>L1: 触发活动显示器抓帧 (过滤0像素虚拟副屏)
            L1->>L1: 内存缩放<=1280px -> 算 64-bit dHash & 16-bin HistDiff
            alt 画面静止 (dHash<=5 且 HistDiff<0.02)
                L1-->>L1: 内存直接丢弃 (0 磁盘写入)
            else 画面有实质变化
                L1->>Cache: 写入 staging/frame_xxx.jpg (50~80KB)
            end
        end
    end

    Note over Cache,L2: 满 15 分钟 或 连续大类应用切换满 3 分钟
    L2->>Cache: 选取批次内 <=4 张高变化帧，内存合成 1 张 1280x720 2x2 拼图
    L2->>DB: 检查 daily_budget_ledger (screen_vlm < 上限?)
    alt 预算充足且 VLM 可用 (本地 Ollama 或云端 VLM)
        L2->>L2: 提交 2x2 拼图 + L0 停留占比 + 上批摘要 + 活跃项目标题
    else 预算耗尽或断网
        L2->>L2: 降级为纯 L0 窗口标题文本归纳 (0 图片上传)
    end
    L2->>DB: 语义合并相邻同主题块 -> 写入 screen_activity_blocks + 异步向量化
    alt storage_mode == burn-after-analysis (默认)
        L2->>Cache: 立即 unlink 本批次全部临时帧与拼图
    else storage_mode == ring-buffer
        L2->>Cache: 仅将 2x2 拼图移入 ring/ 并执行配额 FIFO 淘汰
    end
```

### 5.4 活人感对话、多气泡节奏与主动心跳闭环

- **输入防抖聚合（Input Debounce）**：用户连续发多条短句时，前端/后端提供 `1.5s`（可关闭）轻量聚合窗口，合并成同一轮意图再推理，避免 AI 机械地对每句“在吗”“刚开完会”“好累啊”连吐三篇长文。
- **双通道流式响应**：
  - 普通问题 / 陪伴聊天 → 经 `FastPathRouter` 直出（低延迟）；
  - 纠结/取舍/深度复盘/触发圆桌指令 → 拉起 **4 角色内在议会黑板**（经历与记忆、心理映照、项目与知识、盲区审视 → 综合输出）。
  - 在 `companion` / `intimate` 模式下，模型输出结构化内心独白 `inner_thought` + 气泡数组 `bubbles[]` + 情绪变化 `mood_delta` + 新捕获伏笔 `open_loops[]`；前端按字数节奏间隔 `600–1800ms` 依次呈现气泡，若用户抢先发送新消息，立即通过 `CancellationToken` 中止剩余气泡队列。
- **Rust 后台主动心跳（`ProactivePulseEngine`）**：
  - 每 15 分钟零 Token 跑一次状态评估：
    1. 检查主开关、静默时段（默认 `23:30–08:00`）、冷却间隔（默认 `>= 4h`）、当日主动上限（默认 `<= 2 次`）；
    2. **心流保护检查**：查询 `screen_activity_blocks` 与实时 L0，若最近 20 分钟 `focus_score >= 75` 且无 `stuck_signal`，判定处于心流状态，**强制跳过不打扰**；
    3. 综合计算触发分（伏笔到期 `0.60` / 深夜熬夜或报错卡点 `0.55` / 长时间未联系 `0.35` / 深度任务刚收尾 `0.40`），仅当总分 `>= 0.55` 且预算未满时，调用 1 次轻模型生成 1–2 句克制的关心消息，通过应用内气泡 + 可选 Windows 原生托盘通知送达。

---

## 6. 双模 AI 路由、存储空间与预算量化模型

### 6.1 四槽位独立模型配置（云端 API & 本地 Ollama 全面互通）

| 模型槽位 | 用途 | 本地 Ollama 推荐（RTX 5060 8GB 实测可流畅运行） | 云端 API 推荐（OpenAI / Anthropic 兼容协议） | 降级策略 |
| :--- | :--- | :--- | :--- | :--- |
| **1. 主对话与圆桌 LLM** | 日常聊天、陪伴、内在议会 | `qwen3:8b` / `qwen2.5:7b` | Claude / DeepSeek / GPT / Gemini | 无法降级，清晰提示检查配置 |
| **2. 后台轻任务 LLM** | 记忆抽取、伏笔识别、主动问候、L0 归纳 | `qwen2.5:3b` / 复用槽位 1 | 高性价比 Mini / Flash 模型 | 复用槽位 1 或确定性规则模板 |
| **3. 屏幕视觉 VLM** | 15 分钟 2×2 屏幕拼图语义理解 | **`qwen2.5vl:7b` (Q4) / `qwen3-vl:4b`**（0 费用，不出本机） | 轻量视觉模型（`detail: "low"`） | 预算满/断网自动切 `l0-text-fallback` |
| **4. 向量化 Embedding** | 文档分块、五维记忆、活动块语义向量 | **`bge-m3`** / `nomic-embed-text` | `text-embedding-3-small` / 硅基流动 `BAAI/bge-m3` | 自动退化为 SQLite `FTS5 BM25` |

### 6.2 存储与成本数学边界估算

| 指标 | 阅后即焚模式（默认） | 环形缓存模式（300 MB 上限） | 纯元数据无图模式 |
| :--- | :--- | :--- | :--- |
| **屏幕缓存常驻磁盘** | **< 20 MB**（仅当前 15 分钟 staging 帧，分析完立删） | **严格 ≤ 300 MB**（FIFO 自动淘汰） | **0 B** |
| **全年 `memory.db` 体积**（按日均 8h 工作、3000 篇笔记、5000 条记忆计） | **约 80–160 MB**（含 1024 维 `float32` 向量与 FTS5 索引） | 同左 | 同左 |
| **日均 VLM 调用量**（8h 活跃，15min/批） | **≤ 32 次/天**（硬上限默认 40 次/天） | 同左 | **0 次 VLM** |
| **日均视觉 API 成本** | 本地 Ollama：**¥0 / 天**<br>云端轻量 VLM（`detail: low` 单拼图 ~500–800 tokens）：**约 ¥0.02–0.10 / 天** | 同左 | **≈ ¥0.005 / 天** |

---

## 7. 安全与隐私威胁模型（STRIDE 关键防控）

| 风险场景 | 防控机制 |
| :--- | :--- |
| **私密页面（密码/网银/无痕/隐私日记）被截屏或送云端** | L0 阶段应用黑名单 + 标题正则 + 文档 `ai_excluded` 三层**抓前拦截**；命中直接跳过 `xcap`，连内存都不存；云端 VLM 开启前强制知情弹窗确认。 |
| **截屏泄露进 Obsidian / Git / iCloud 同步目录** | 屏幕缓存强绑定系统 `%LOCALAPPDATA%\Ambra\screen-cache\`，硬编码禁止将缓存目录设在 Vault 内（路径校验拦截）。 |
| **API Key 明文泄露** | 全部密钥写入 OS Keyring，配置文件只存 Provider/BaseURL/ModelName，日志与导出器统一做密钥脱敏正则过滤。 |
| **已遗忘/被拒绝的记忆再次被 AI 提取“诈尸”** | `memory_tombstones` 永久记录 `fingerprint` / `suppression_hash` / `normalized_content_hash`，所有写入路径强制过墓碑守卫。 |
| **AI 编造引用或把自身幻觉沉淀为原始事实** | 所有记忆与圆桌结论必须绑定可核验的 `source_refs`；AI 生成的归档讨论打上 `origin: ai-discussion` 标记，不作为独立一手事实权重提升。 |
| **后台任务失控刷爆 API 账单** | `daily_budget_ledger` 按日按桶计数硬封顶；VLM 连续 3 次报错触发指数退避与熔断降级。 |

---

## 8. 面向大众用户的 Windows 一键 `.exe` 分发架构

- **安装器类型**：Tauri 2 内置 NSIS（`Ambra_x.x.x_x64-setup.exe`），配置：
  - `installMode: "currentUser"`（普通用户无需管理员权限、不弹红色安全警告即可一键安装）；
  - `languages: ["SimpChinese", "English"]`（全中文向导）；
  - `webviewInstallMode: { type: "downloadBootstrapper" }`（Win10/11 绝大部分内置秒装，旧机自动兜底）；
  - 安装完自动创建桌面快捷方式与开始菜单，支持开机自启（默认关闭，用户可在设置勾选）与系统托盘最小化。
- **绿色便携版**：同步发布免安装单文件 `ambra.exe`（若检测到同目录存在 `portable.flag`，将数据与缓存写于同级 `data/` 目录）。
- **零门槛首次引导**：装完打开 30 秒内即可开始写第一篇类 Obsidian 笔记；AI 与屏幕感知均为渐进式解锁，绝不强制填 Key 才让进主界面。

---

## 9. 关键架构决策记录（ADR）

- **ADR-001：选择 Tauri 2 (Rust) 而非 Electron** — 目标用户需要 24h 系统托盘常驻、低耗原生屏幕感知与 20MB 级一键 `.exe` 安装包，Rust 在内存、包体、Win32 API 直调与零子进程开销上具备绝对优势。
- **ADR-002：选择 `SQLite + sqlite-vec + FTS5` 而非 Qdrant / Chroma / LanceDB** — 面向大众的一键 `.exe` 客户端不能要求用户部署任何外部服务；单文件 SQLite 静态编入、支持事务、迁移简单、备份即复制一个文件，百万级以内向量检索延迟 `< 20ms`，综合工程复杂度最优。
- **ADR-003：选择 Append-Only + 四时间戳软失效而非写时覆盖删除** — 吸收 `Mem0 v3+` 与 `Graphiti` 教训，保护用户长期记忆历史完整性，降低写入阶段幻觉误伤。
- **ADR-004：屏幕分析默认采用 15 分钟 2×2 拼图 + 阅后即焚** — 在“真正看懂用户工作上下文”、“硬盘不爆盘”、“API 费用可承受”三者之间取得最佳帕累托平衡。
- **ADR-005：坚持 Markdown Vault 为文档事实源、SQLite 为认知记忆事实源** — 满足“像 Obsidian 一样自由管理本地文档”与“像大脑一样用向量库沉淀演化记忆”的双重诉求。
- **ADR-006：后端全量 Rust 托管后台任务** — 确保关闭主窗口进入托盘后，文件监听、屏幕批处理、记忆反刍与主动心跳 100% 持续运转。
- **ADR-007：Rust 原生 Pi 风格 Agent Loop（`ambra-pi-agent`）** — 在纯 Rust 内移植 Pi 的 `agentLoop`、`steer`/`followUp` 队列、`beforeToolCall`/`transformContext` 钩子与 7 个原生工具，实现零 Node.js 子进程依赖的一键 `.exe` 分发（保留 `rpc_bridge.rs` 供外部 `pi` CLI 扩展）。
- **ADR-008：默认开启的云端隐私脱敏（`PrivacyShield`）与本地 WinRT OCR Fail-Closed 涂黑** — 针对非本机回环地址的所有云端模型（含远程 Ollama）默认执行双向 HMAC-SHA256 确定性占位符脱敏与流式 SSE 还原；云端视觉图片先经 Windows 原生 OCR 涂黑敏感文字像素，OCR 不可用时 fail-closed 阻断并降级纯文本摘要，避免原图明文外泄。
- **ADR-009：三层落地记忆与首次启动人生深访** — 当前已完整落地 `L0 Core Memory Blocks`（按边界置顶 + 预算裁剪）、`L2 Candidate Pool`（含墓碑防诈尸）与 `L3 5D Vector Store`（含双时间轴演化链与 ACT-R 召回），并通过首次启动 `AskUserQuestion` 风格人生深访冷启动五维记忆基线。
