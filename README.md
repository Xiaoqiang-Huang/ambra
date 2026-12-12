# Ambra（琥珀）

> **Local-First Obsidian-Style Knowledge Workspace × Embedded Vector Memory × Lifelike Companion × Opt-in Desktop Screen Sense**

Ambra（琥珀）是一款面向个人用户的**独立开源本地优先桌面客户端**（基于 Tauri 2 + Rust + React/CodeMirror 6 + SQLite `sqlite-vec`/`FTS5`），旨在将流动的日常记录、本地 Markdown 知识库、长期向量记忆沉淀与“真正懂你的活人感陪伴”融为一体，并打包为极轻量的 Windows 一键 `.exe` 安装程序。

## 核心特性

- **类 Obsidian 本地文档工作区**：直接读写任意本地 Markdown 文件夹（100% 兼容打开已有 Obsidian Vault），内置 CodeMirror 6 Live Preview、`[[双链]]` 自动补全与重命名同步、反向链接与实时文件监听。
- **嵌入式本地向量记忆库**：单文件 `SQLite + sqlite-vec + FTS5`（零 Docker / Python / 外置数据库依赖），结合双时间轴演化（Graphiti）、心智模型预计算（Hindsight）、情景聚类（EverMemOS）与 ACT-R 激活衰减，支持墓碑防回流。
- **活人感陪伴与内在议会**：支持 `twin`（清醒分身）/ `companion`（温暖陪伴）/ `intimate`（深度亲密）三档关系模式，内心独白（OS）与多气泡节奏分离，内置 4 角色内在议会圆桌与低打扰后台主动心跳。
- **PC 端屏幕感知与语义分析（默认关闭）**：Rust 原生低耗采集（`active-win-pos-rs` + `xcap` + 双指标帧去重），三层抓前隐私黑名单，15 分钟 2×2 拼图 VLM 分析，OS 外部缓存默认**阅后即焚（常驻 `< 20 MB`）**且支持每日预算硬封顶。
- **双模 AI 与大众零门槛安装**：同时支持云端 API（BYOK）与本机 Ollama 离线模型；产出免管理员一键 `.exe` 安装包（约 `15–25 MB`）。

## 工程文档

- [详细架构设计方案（ARCHITECTURE.md）](./docs/architecture/ARCHITECTURE.md)
- [详细程序设计文档（DETAILED_DESIGN.md）](./docs/design/DETAILED_DESIGN.md)
- [贡献与 Git 工程规范（CONTRIBUTING.md）](./CONTRIBUTING.md)

## 开源协议

本项目基于 [MIT License](./LICENSE) 开源。
