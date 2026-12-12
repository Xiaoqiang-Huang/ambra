# 示例桌宠角色包

本文件夹只包含 `pet.json` 和这份说明，**不附带任何图片**。请放入你自己有权使用的图片后再导入：

| 文件 | 对应情绪 | 是否必需 |
| --- | --- | --- |
| `idle.png` | 待机 | 必需 |
| `happy.gif` | 开心（支持 GIF / APNG / WebP 动图） | 可选 |
| `thinking.png` | 思考 | 可选 |
| `sleepy.png` | 犯困 | 可选 |

还可以在 `sprite.states` 中添加 `working`、`shy`、`focus`；缺失的情绪会自动回退到 `idle`。

导入方式：Ambra → 系统设置 → 桌宠角色 → **导入角色文件夹**，选择本文件夹。

更省事的方式：直接使用设置页里的 **角色制作器**，逐个选择图片即可自动生成角色包。

完整说明见仓库 `docs/customization/PET_CHARACTERS.md`。
