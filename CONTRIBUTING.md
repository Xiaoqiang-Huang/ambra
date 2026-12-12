# Ambra 贡献与 Git 工程治理规范

本项目严格遵循一线工程团队的 Git 协作流程、代码审查标准与自动化质量门禁，确保每次改动可追溯、可回滚、零隐患。

## 1. 分支模型（GitHub Flow）

- **`main`**：受保护主分支，始终保持可随时构建和发布 `.exe` 的稳定状态，**禁止直接向 `main` 推送提交**。
- 所有研发、文档、修复均须从最新的 `main` 切出短期分支，完成自测与 Code Review 后通过 Pull Request（PR）合并回 `main` 并删除源分支。

## 2. 分支命名规范

统一格式：`<type>/<description>`（全小写字母、数字、连字符 `-`、斜杠 `/` 或版本号点 `.`）。

| 前缀 | 用途 | 示例 |
| :--- | :--- | :--- |
| `feature/` | 新功能研发（可关联工单/Issue 号） | `feature/42-vector-memory-recall` |
| `bugfix/` | 普通缺陷修复 | `bugfix/88-wikilink-rename-escape` |
| `hotfix/` | 线上紧急修复（附版本号） | `hotfix/v0.1.1-cache-cleanup-race` |
| `release/` | 版本发布准备（附语义版本号） | `release/v0.2.0` |
| `chore/` | 构建脚本、依赖、工程配置变动 | `chore/setup-tauri-nsis-bundle` |
| `docs/` | 架构、设计、用户文档更新 | `docs/architecture-and-design` |
| `refactor/` | 不改变外部行为的代码重构 | `refactor/split-screen-pipeline` |
| `test/` | 补充单元测试或集成测试 | `test/add-proactive-guard-matrix` |

自动化校验正则：`^(main|develop|(feature|bugfix|hotfix|release|chore|docs|refactor|test)/[a-z0-9][a-z0-9._/-]*)$`

## 3. Commit Message 规范（Conventional Commits）

格式：

```text
<type>(<scope>): <subject>

[optional body]

[optional footer(s)]
```

- **允许的 `type`**：`feat`、`fix`、`docs`、`style`、`refactor`、`perf`、`test`、`chore`、`build`、`ci`、`revert`
- **常用 `scope`**：`repo`、`docs`、`vault`、`editor`、`db`、`memory`、`companion`、`council`、`screen`、`ai`、`ui`、`ipc`、`tauri`、`ci`
- **三大黄金原则**：
  1. **单一职责**：每个提交只解决一个独立问题；
  2. **精简可控**：常规代码单次提交净变更建议 **≤ 300 行**，单个 PR 建议 **≤ 500–800 行**（纯设计文档与自动生成锁文件除外）；
  3. **提交前自测**：每次提交前必须通过本地格式化、静态检查与相关单元测试。

## 4. Code Review 与分支保护要点

- **分支保护**：`main` 禁止 force-push，合并前必须通过全部 CI 门禁与审查；团队协作阶段启用至少 **2 人审批**（核心安全/隐私/存储模块 **3 人审批**）。
- **审查重点清单**：
  - 风格合规（ESLint / Prettier / `cargo fmt` / `cargo clippy -D warnings`）
  - 核心模块测试覆盖率 **≥ 80%**
  - 无多余依赖、无未清理调试代码
  - 无硬编码密钥、Token 或敏感数据泄露（尤其严查屏幕采集与记忆隐私边界）

## 5. 自动化工具链

本地克隆后请立即启用内置 Git Hooks：

```powershell
git config core.hooksPath .githooks
```

- `pre-commit`：检查敏感信息泄露、代码格式化与静态检查、代码变更行数预警（> 300 行提示拆分）；
- `commit-msg`：执行 Conventional Commits 校验（优先调用 `commitlint`，无 `node_modules` 时自动回退内建正则校验）；
- `pre-push`：校验分支命名规范、阻断直接推送 `main`（支持显式紧急运维豁免变量，默认严格拦截）。

## 6. Tag 与语义化版本管理

遵循 SemVer `v<MAJOR>.<MINOR>.<PATCH>`：
- `MAJOR`：破坏性架构/数据格式/API 不兼容变更；
- `MINOR`：向下兼容的新增功能；
- `PATCH`：向下兼容的 Bug 修复与安全加固。

推送形如 `v0.1.0` 的 Tag 将自动触发 `.github/workflows/release.yml` 构建并发布 Windows `.exe` 安装包。
