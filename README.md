# Ambra（琥珀）

> **Local-First Obsidian-Style Workspace × Embedded 5D Vector Memory × Lifelike Companion × Opt-in PC Screen Sense**

[English Documentation (README_EN.md)](./README_EN.md)

Ambra（琥珀）是一款面向个人用户的**独立开源本地优先桌面客户端**（基于 `Tauri 2` + `Rust` + `React 19` + `CodeMirror 6` + `SQLite / sqlite-vec / FTS5`），将自由掌控的本地 Markdown 知识库、零外置依赖的嵌入式五维向量记忆、具备情绪与节奏的活人感陪伴，以及默认关闭、严格隐私隔离的 PC 屏幕语义感知融为一体，最终打包为极轻量的 Windows 免管理员一键 `.exe` 安装程序与绿色便携版。

---

## 一、核心四大支柱

### 1. 类 Obsidian 本地优先文档工作区
- **100% 兼容已有 Obsidian Vault**：直接读写任意本地 `.md` 文件夹，原始 Markdown 文件永远是唯一事实源（SSOT），随时可用其他编辑器协作，零厂商锁定。
- **CodeMirror 6 完整编辑栈**：支持 **实时预览（Live Preview）**、**源码（Source）**、**阅读（Reading）** 三模式无损切换；内置 `[[双链]]` 自动补全与 `Ctrl+Click` 跳转、任务复选框点击切换、YAML Frontmatter 折叠、Callout 渲染及剪贴板图片自动保存至 `Attachments/`。
- **重命名全库双链同步与实时监听**：重命名笔记时自动重写全库指向它的 `[[Wikilink]]`（保留别名与 `#Heading` 锚点，跳过代码块）；由 Rust `notify` 引擎以 `300ms` 防抖实时同步外部文件变更。
- **内置效率视图**：`Ctrl+O` 快速切换、`Ctrl+Shift+F` 混合全文/向量检索、大纲（TOC）与反向链接检查器、知识图谱（Graph View）。

### 2. 嵌入式 `sqlite-vec` + FTS5 五维人格记忆引擎
- **单文件内嵌认知库，零外部服务依赖**：基于静态编译的 `SQLite + sqlite-vec + FTS5`，无需安装 Docker、Python 或外置向量数据库。
- **五维长期记忆分类**：
  1. `01-profile-relations`（档案与关系）
  2. `02-life-episodes`（人生经历）
  3. `03-principles-lessons`（原则与教训）
  4. `04-ideas-questions`（想法与问题）
  5. `05-psychology-patterns`（心理与模式）
- **混合召回与双时间轴演化**：结合 `sqlite-vec` 向量 KNN 与 `FTS5 BM25`（RRF `k=60` 融合）、ACT-R 激活衰减以及 `boundary` 红线记忆置顶；新旧事实冲突时采用四时间戳（`valid_at` / `invalid_at` / `created_at` / `expired_at`）链式演化而非覆盖删除。
- **L2 人工审校与不可逆墓碑**：低置信度与心理模式条目先进入 L2 候选池等待确认；被拒绝或显式遗忘（Forget）的条目写入 `memory_tombstones` 永久拦截，杜绝后续自动提取“诈尸回流”。支持导出只读镜像 `Ambra/Self-Overview.md` 与旧版 Vault / 日记导入。

### 3. 基于开源 Pi 引擎的智能体、4 角色内在议会、自定义主题与互动桌宠
- **开源 Pi Agent 核心引擎（`ambra-pi-agent`，基于 MIT 开源项目 `earendil-works/pi`）**：支持嵌套 `agentLoop`（并行/串行工具执行、`beforeToolCall` 隐私红线拦截、截断安全保护、实时 `steering` 插话纠偏与 `followUp` 追问队列，以及可选外部 `pi --mode rpc` 桥接），内置 7 个本地安全工具（`vault_search`、`vault_read`、`vault_write_note`、`memory_recall`、`memory_stage_candidate`、`open_loop_create`、`pet_express`）。
- **三档关系模式与可扩展自定义主题系统**：支持 `twin`（清醒分身 · 默认）、`companion`（温暖伙伴）、`intimate`（深度亲密）三档关系模式；内置 **暖羊皮纸（Light）**、**黑曜石（Dark）** 与跟随系统，并提供「外观与主题」内置**主题设计器**（颜色变量、背景图透明度/模糊、安全过滤额外 CSS、实时预览）与本地主题包文件夹导入（详见 [docs/customization/THEMES.md](./docs/customization/THEMES.md)）。
- **可自定义互动桌宠与开源 `l2d` Live2D 引擎**：内置全身动态篮球练习生原创矢量桌宠「练习生阿坤」，支持工作台停靠与**独立透明置顶 Windows 桌面桌宠窗口**，同时支持用户通过「桌宠角色」制作器或角色包文件夹导入自己的静态/动图（PNG / GIF / WebP / APNG，可选全息投影与悬浮动效）或本地 Live2D（`.model3.json`）模型（详见 [docs/customization/PET_CHARACTERS.md](./docs/customization/PET_CHARACTERS.md)）。
- **Valence–Arousal 情绪基调与自然多气泡节奏**：内心独白（Inner Thought）可折叠隔离；回复通过 `BubbleDispatcher` 按自然打字节奏分段送达，用户中途插话会立即停止后续气泡并把未读气泡（`interruptedUnreadBubbles`）转入下轮上下文。
- **4 角色内在议会圆桌（Inner Council）**：遇到复杂取舍或心理内耗时，自动或手动触发 **经历与记忆 / 心理映照 / 项目与知识 / 盲区审视** 四角色两轮黑板推演，并支持实时插话与严格引用清洗。
- **心流保护主动心跳 & 全局快速捕获**：Rust 后台每 15 分钟零 Token 预检；当检测到处于高专注心流（`focus_score >= 75` 且无卡点）或夜间免打扰时段时自动静音；配合系统托盘与全局快捷键 `Ctrl+Shift+Space` 随时呼出无边框 Quick Capture 胶囊记录闪念。

### 4. 默认关闭的隐私优先 PC 屏幕感知（Screen Sense）
- **默认关闭 + 显式知情同意**：出厂默认 `enabled: false`，必须在设置中阅读并确认授权弹窗（明确告知当前视觉槽位为本地离线 Ollama 还是云端 VLM）后才会启动。
- **三层抓前隐私黑名单**：在调用底层截屏（`xcap`）**之前**即拦截：
  1. 进程黑名单（如 `1password`、`bitwarden`、`keepass`、`lockapp`、网银客户端及自定义进程）；
  2. 窗口标题正则黑名单（如 `InPrivate`、`Incognito`、密码、登录、验证码、银行、`.env`、`secret`、`token`）；
  3. 当前活跃 Ambra 笔记若含 `ai_processing: false`、`privacy: sensitive` 或 `#private` / `#绝密` 标签，自动阻断采集。
- **低耗帧差分与 2×2 拼图成本治理**：L0（`active-win-pos-rs` + Win32 `GetLastInputInfo`）识别离开空闲（AFK）；L1 过滤虚拟显示器后基于 **64-bit dHash + 16-bin 灰度直方图** 丢弃静态重复帧；每 15 分钟将最多 4 帧合成为 1 张 `1280×720` 带时间戳 2×2 拼图送入 VLM，并支持生成**晚间日记草稿**。

---

## 二、技术架构与 Cargo Workspace 拓扑

```mermaid
flowchart TB
    UI["React 19 + TypeScript + CodeMirror 6\n(Luminous Glass 3-Pane UI)"]
    IPC["Tauri 2 IPC (Commands / Events / Tray / Global Shortcut)"]
    subgraph Rust["Rust Workspace (src-tauri)"]
        ORCH["ambra-memory | ambra-companion | ambra-vision"]
        INFRA["ambra-vault | ambra-db | ambra-ai | ambra-core"]
        BRIDGE["127.0.0.1:27183 Axum HTTP Bridge"]
    end
    OS["Local Vault (*.md) | SQLite + sqlite-vec + FTS5 | OS Keyring | Isolated Screen Cache"]

    UI <--> IPC <--> ORCH
    IPC <--> INFRA
    IPC <--> BRIDGE
    ORCH --> INFRA
    INFRA <--> OS
```

| 层级 | 模块 / Crate | 核心职责 |
| :--- | :--- | :--- |
| **前端界面** | `src/` (`React 19`, `Zustand`, `CodeMirror 6`, `l2d`) | Light / Dark / Custom 自定义主题设计器、宽幅无挤压编辑器（快捷排版栏 + `/` 斜杠菜单 + 专注模式）、五维记忆图谱、时间轴、陪伴舱与可自定义互动桌宠 |
| **宿主壳层** | `src-tauri/src/` | 单实例守护、系统托盘、透明置顶桌宠窗口、`DbWriteActor`、Tokio 后台调度器、OS Keyring、本地 HTTP Bridge |
| **Layer 2** | `ambra-memory`, `ambra-vision`, `ambra-companion` | 5D 混合召回与双时间轴演化、抓前隐私过滤与 2×2 拼图、7 工具 Pi Agent 编排/情绪状态机/内在议会/主动脉冲 |
| **Layer 1** | `ambra-vault`, `ambra-db`, `ambra-ai`, `ambra-pi-agent` | 原子读写与双链重写、`SQLite WAL + sqlite-vec + FTS5`、多模型原生工具调用与开源 Pi `agentLoop` 核心引擎 |
| **Layer 0** | `ambra-core` | 纯领域模型、统一错误码 `AmbraError`、路径安全守卫 `resolve_safe_vault_path` |

---

## 三、双模 AI 配置指南（云端 BYOK 与本地 Ollama）

在「系统设置 → 模型与外观」中可为 **Chat（对话主槽位）**、**Background（夜间反刍与提炼）**、**Vision（屏幕 2×2 拼图理解）**、**Embedding（向量嵌入）** 四个槽位独立选择供应商：

### 方案 A：100% 本地离线（Ollama）
适合注重极致隐私或无网络环境：
1. 安装并启动 [Ollama](https://ollama.com/)（默认监听 `http://127.0.0.1:11434`）。
2. 拉取推荐模型：
   ```powershell
   # 对话与后台推理
   ollama pull qwen2.5:7b
   # 屏幕感知多模态视觉（可选）
   ollama pull qwen2.5vl:7b
   # 中文/多语种本地向量嵌入
   ollama pull bge-m3
   # 或轻量英文/通用向量嵌入
   ollama pull nomic-embed-text
   ```
3. 在 Ambra 设置页点击 **「检测本地 Ollama」**，即可一键填充检测到的模型并测试连通性。

### 方案 B：云端 API（BYOK，自带密钥）
- 支持 **OpenAI / 兼容接口**（如 DeepSeek、SiliconFlow、OpenRouter 等）与 **Anthropic**。
- 所有 API Key **仅写入操作系统凭据管理器（Windows Credential Manager / OS Keyring）**，绝不以明文形式写入 `config.json` 或 Vault。
- 若暂不配置任何 AI 或处于离线状态，本地 Markdown 编辑与 `FTS5 BM25` 全文检索依然 **100% 可用**。

---

## 四、浏览器扩展本地桥接（`127.0.0.1:27183`）

Ambra 内置仅监听本机回环地址 `127.0.0.1:27183` 的轻量 HTTP Bridge（可在设置中修改端口 `1024–65535` 或禁用），与 Chrome / Edge 网页采集扩展协议完全兼容：

1. 打开浏览器 `chrome://extensions` 或 `edge://extensions`，开启右上角 **开发者模式**，点击 **加载已解压的扩展程序** 并选择扩展目录。
2. 在 Ambra「系统设置 → 隐私黑名单与桥接」中确认桥接状态为 **运行中**。
3. 复制页面显示的 **监听端点**（如 `http://127.0.0.1:27183`）与 **配对令牌**（支持一键显示/隐藏、复制与「重新生成配对令牌」），粘贴到浏览器扩展配置中。
4. 首次连接时若浏览器弹出“允许访问本机设备或本地网络”提示，请选择 **允许**。
5. 扩展支持项目列表同步（`GET/POST /v1/projects`）、网页 AI 对话落盘（`POST /v1/conversations`）与网页划词高亮采集（`POST /v1/highlights`），写入当前打开的 Vault 并自动触发增量索引。

---

## 五、隐私安全与磁盘空间治理承诺

- **物理路径严格隔离**：
  - 笔记文档位于你自选的 **Vault 目录**（零截图落盘）。
  - 认知向量库位于 `%APPDATA%\Ambra\vaults\<vault_id>\memory.db`。
  - 屏幕临时缓存位于 `%LOCALAPPDATA%\Ambra\screen-cache\<vault_id>\`（启动与启用前强制校验不得位于 Vault 内部）。
- **默认阅后即焚（`< 20 MB`）**：默认 `burn-after-analysis` 模式下，15 分钟微批次分析提交后立即物理删除临时帧与拼图，稳态磁盘占用 `< 20 MB`；若切换为 `ring-buffer`（环形缓存）也受配额上限与定时 `CacheSweeper` 自动驱逐管控；或选择 `metadata-only` 完全不截屏。
- **预算硬封顶与自动降级**：达到每日 VLM 预算上限（默认 `40 次/天`）或离线时，自动切换为 `l0-text-fallback` 纯窗口元数据摘要（零图像上传）。
- **随时一键暂停或销毁**：系统托盘与控制台均提供 **暂停 30 分钟**、**暂停今日** 与 **立即销毁今日缓存与记录**。

---

## 六、安装使用与绿色便携模式（Windows）

### 方式 1：一键安装版（推荐）
- 前往 Releases 下载 `Ambra_0.1.0_x64-setup.exe`。
- 采用 `currentUser` 用户级 NSIS 安装包（支持简体中文 / English 界面），**无需管理员权限（无 UAC 弹窗）**，双击即可完成安装。

### 方式 2：绿色便携版（`portable.flag`）
- 下载独立可执行文件 `ambra.exe` 放入任意目录（如 U 盘或自定义软件盘）。
- 在 `ambra.exe` 同级目录下创建一个空文件命名为 **`portable.flag`**。
- 启动后，Ambra 会将配置、认知数据库与屏幕临时缓存全部隔离存储在同级 **`./data/`** 目录中，不在系统 `C:` 盘 `%APPDATA%` 留下数据。

---

## 七、开发者构建与测试指南

### 环境依赖
- **Node.js** `>= 22`（推荐 `22` 或 `24`）
- **Rust** 工具链（`rustup` + `cargo`、`rustfmt`、`clippy`）
- **Windows**：Visual Studio Build Tools（MSVC C++ 生成工具）与 WebView2 运行时

> 可选：如果为了节省 `C:` 盘空间将 Rust 工具链安装在其他盘符（例如 `E:\dev`），可在 PowerShell 中先设置环境变量：
> ```powershell
> $env:RUSTUP_HOME = "E:\dev\rustup"
> $env:CARGO_HOME = "E:\dev\cargo"
> $env:Path = "E:\dev\cargo\bin;$env:Path"
> ```

### 常用开发、校验与打包命令

```powershell
# 1. 安装前端依赖并启用 Git 提交规范钩子
npm ci
npm run prepare:hooks

# 2. 前端类型检查、ESLint、单元测试与覆盖率门禁（Lines/Functions >= 80%, Branches >= 75%）
npm run check
npm run test:coverage

# 3. 生产构建与 Playwright 端到端测试（默认调用本机 Microsoft Edge）
npm run build
npm run test:e2e

# 4. Rust 工作区格式、Lint 与全量测试
cargo fmt --manifest-path src-tauri/Cargo.toml --all -- --check
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path src-tauri/Cargo.toml --workspace

# 5. 构建 Windows NSIS 一键安装包与独立 exe
npm run tauri build -- --bundles nsis
```

---

## 八、工程文档与开源协议

- [详细架构设计方案（ARCHITECTURE.md）](./docs/architecture/ARCHITECTURE.md)
- [详细程序设计文档（DETAILED_DESIGN.md）](./docs/design/DETAILED_DESIGN.md)
- [贡献与 Git 工程规范（CONTRIBUTING.md）](./CONTRIBUTING.md)

本项目基于 [MIT License](./LICENSE) 开源。
