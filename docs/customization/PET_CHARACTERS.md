# Ambra 自定义桌宠角色制作与部署指南

Ambra 默认内置 MIT 开源社区二创「铁山坤」`8×9` 透明帧动画桌宠（铁山靠、黑高领白背带、灰格西裤与篮球运球），同时支持你使用自己拥有使用权的静态图片、透明动图（GIF / WebP / APNG）、**更多社区 Codex / DSH `8×9` 精灵图动画包**，或 Live2D 模型（`.model3.json`），制作并部署专属桌面陪伴角色。

> **版权提示**：请仅在个人本地使用你拥有合法授权的素材，切勿将未获授权的第三方版权角色素材上传至公开仓库或对外再分发。

---

## 一、快速上手：用自己的图片做一个角色包（例如 `nailong` 奶龙）

### 方式 1：客户端内置「角色制作器」（推荐，1 分钟完成）
1. 提前在电脑上准备好你自己的透明背景图片或动图（支持 `PNG / JPG / WebP / GIF / APNG`），至少需要一张「待机」图；想让角色更生动，可额外准备开心、思考、工作中、害羞、专注、犯困等情绪图。
2. 打开 Ambra → **系统设置 → 桌宠角色**。
3. 在「角色制作器」中填写角色名称（例如：`奶龙`）与可选打招呼台词。
4. 为「待机（必需）」及其他你想配置的情绪分别选择图片（未选的情绪会自动回退到待机图）。
5. 按喜好勾选：
   - **全息效果**：自动为角色叠加半透明全息投影、细扫描线与边缘青色辉光（无多余底座）。
   - **悬浮动画**：让角色在桌面轻盈上下呼吸漂浮。
6. 点击 **生成并使用角色**，工作台桌宠与独立透明置顶桌宠窗口都会实时切换！

### 方式 2：手动整理文件夹后导入
1. 新建文件夹（例如 `nailong/`），放入你的图片与 `pet.json`（参考 [examples/custom-sprite-pet](./examples/custom-sprite-pet)）：
   ```text
   nailong/
   ├── pet.json
   ├── idle.gif
   ├── happy.gif
   ├── thinking.gif
   └── focus.gif
   ```
2. 编写 `pet.json`：
   ```json
   {
     "schema": 1,
     "id": "nailong",
     "name": "奶龙",
     "author": "Local User",
     "version": "1.0.0",
     "renderer": "sprite",
     "sprite": {
       "states": {
         "idle": "idle.gif",
         "happy": "happy.gif",
         "thinking": "thinking.gif",
         "focus": "focus.gif"
       },
       "width": 180,
       "height": 180
     },
     "effects": {
       "hologram": false,
       "float": true
     },
     "lines": {
       "greeting": ["嗨！今天也要开心写笔记哦~"],
       "idle": ["要不要来一轮 25 分钟专注？"]
     }
   }
   ```
3. 在 **系统设置 → 桌宠角色** 点击 **导入角色文件夹** 选择 `nailong/` 即可安装。

---

## 二、在线社区目录、GitHub 链接与 `.zip` 压缩包一键安装

Ambra 原生兼容社区广泛流行的 **OpenAI Codex 桌宠格式（`8 列 × 9 行`，单格 `192×208`）** 与 **DSH 精灵图仓库结构**，并提供三种零门槛安装方式：

1. **内置「开源社区桌宠目录」（`awesome-codex-pet`，388+ 免费角色）**：
   - 打开 **系统设置 → 桌宠角色**，在「开源社区桌宠市场」点击 **加载社区开源目录**；
   - 按中英文名、作者或分类（游戏角色 / 动漫角色 / 吉祥物 / 动物伙伴 / 网络梗图等）搜索预览，点击 **一键安装** 即可自动下载并切换。
2. **输入 GitHub 仓库或 HTTPS `.zip` 链接一键下载安装**：
   - 直接输入 `owner/repo`（例如 `timerring/codex-pet-naiwa`、`chen0416ccc-cpu/cxk-codex-pet`）、完整 GitHub 仓库链接，或任意 HTTPS `.zip` 直链，点击 **下载并安装** 即可。
3. **本地 `.zip` 压缩包 / 文件夹导入**：
   - 点击 **导入 ZIP 压缩包** 可直接选择从 GitHub 下载的 `Download ZIP`（自动解包外层目录，无需手动解压）；
   - 点击 **导入角色文件夹** 可直接选中以下任意目录，自动跳过无关脚本文件并安全导入精灵图与可选完成提示音：
     - Codex 仓库根目录（含 `pets/<id>/pet.json` 与 `spritesheet.webp`）
     - 单个 Codex 桌宠目录（含 Codex 格式 `pet.json` 与 `spritesheet.webp`）
     - DSH 仓库目录或 `assets/` 目录（含 `spritesheet.webp` / `spritesheet.png` 及可选 `voice.mp3`）
   - 也支持自行编写标准 Ambra `renderer: "spritesheet"` 的 `pet.json`，自由指定 `cols` / `rows` / `fps` / 每行有效帧数 `frames` 与 `sound` 音效路径。

---

## 三、导入本地 Live2D 角色包

将合法获取的 Cubism 2/3/4/5 模型目录整理为：
```json
{
  "schema": 1,
  "id": "my-live2d-pet",
  "name": "我的 Live2D 桌宠",
  "author": "Creator",
  "version": "1.0.0",
  "renderer": "live2d",
  "live2d": {
    "model": "model/character.model3.json",
    "scale": 1.0
  }
}
```
通过 **导入角色文件夹** 安装后，Ambra 会通过 Tauri 本地 `asset` 协议离线加载模型，无需公网托管。

---

## 四、支持的情绪状态与安全限制

- **7 种情绪键**：`idle`（待机，必填）、`happy`（开心/摸头）、`thinking`（思考）、`working`（Pi Agent 执行工具）、`shy`（害羞/戳一戳）、`focus`（25 分钟专注番茄钟）、`sleepy`（犯困）。
- **安装目录**：`%APPDATA%\Ambra\pets\<id>\`（便携模式为 `data\pets\<id>\`）。
- **体积与扩展名约束**：单个角色包总大小 ≤ `60 MB`，禁止符号链接与路径穿越；支持图片（`png/jpg/jpeg/webp/gif/apng`）、提示音（`mp3/wav/ogg`）与 Live2D 资产（`json/moc/moc3/mtn/physics/pose/exp/motion3/exp3/physics3/cdi3`）。
