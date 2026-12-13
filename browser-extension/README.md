# Ambra Web AI Capture（配套浏览器扩展）

用于将 ChatGPT / Claude / Gemini / DeepSeek / 通义千问 / 豆包 / Perplexity 等网页 AI 对话及任意网页划词高亮一键采集保存到本地 **Ambra（琥珀）** 知识库。

## 安装步骤（Chrome / Edge）
1. 打开 **Ambra** 客户端 → 进入 **系统设置 → 隐私脱敏与桥接**，确认本地 HTTP 桥接已开启（默认 \http://127.0.0.1:27183\），并复制 Bearer Token。
2. 在 Chrome 或 Edge 地址栏输入 \chrome://extensions\（或 \edge://extensions\），开启右上角 **开发者模式**。
3. 点击 **加载已解压的扩展程序**，选择本目录（\rowser-extension/\）。
4. 点击扩展图标，填入本地地址 \http://127.0.0.1:27183\ 与复制的 Token，即可一键采集对话或右键收藏网页划词。