# Todo: UI 跟进·icon-adoption

- @author 十四叔
- @date 2026/12/14
- spec：`docs/specs/SPEC-ui-icon-adoption.md` ｜ plan：`tasks/plan-ui-icon-adoption.md`

## 任务

- [x] T1 8 个框架按钮 `.icon()` 接线（settings.rs）—— 实际 8 处接线：恢复默认 `Retry` / 删除 `Trash` / 加源 `Plus` / 移除 `Trash` / 激活 `Check` / 付费层 `Star`×2 / 去激活 `Key`；**退出合并 toggle 偏差记档**（`Button::icon` 静态无 bind，随态文案配固定图标会在另一态读错 → 保持纯文字）
- [x] T2 四页签 `.tab_icon()`（Settings/List/Key/Info）
- [x] T3 on_accent 清扫（settings.rs 全部 accent 底标签 + `format_btn` + pick_list `accent_ink` 字段 + analysis_panel `accent_ink` 字段；过期注释已清。保留例外：算符双底钮 / 步进灰底钮 / Checkbox 反白）
- [x] T4 新锁 5 条 + 全量验证：**553 绿**（186+353+11+3）/ clippy 0 / fmt 过
- [x] T5 记账（验收 K 组已入总清单 + 本文件 + spec 回填；review APPROVE；code-simplify 收口）

## 新锁与 A/B 记录

| 锁 | 抓什么 | A/B |
|---|---|---|
| `license_buttons_row_fits_card_width` | 许可页两钮连图标不越卡内容宽 | 前瞻守卫（图标加宽即可能红） |
| `merge_actions_row_fits_card_width` | 加源+移除行连图标不越卡宽 | 同上 |
| `settings_card_glyphs_start_within_content_width` | 卡上墨迹起点不越内容右缘（粗溢出；精确观感归 K1，局限已注释） | 同上 |
| `accent_labels_use_on_accent_ink` | 暗色卡零纯白文字 + 浅色有白字（绑定接通） | **改回 `Color::WHITE` 精确红**（暗色白字计数 2） |
| `highlighted_row_ink_follows_theme_on_accent` | pick_list 高亮行墨色 = `on_accent` 且暗色零纯白 | **改回 `Color::WHITE` 精确红** |

## 人工验收（✅ 2026-12-14 用户实机全过，双主题）—— 清单以 `tasks/acceptance-pending.md` K 组 K1–K5 为准

- [x] K1 设置卡：四页签图标（四态色跟随）、许可页两钮图标
- [x] K2 合并源弹层：加源…/移除/退出合并 图标与布局不越界
- [x] K3 导出/列管理/会话弹层：恢复默认/删除/格式钮（无图标）布局正常
- [x] K4 暗色主题：accent 底前景（许可页/合并弹层/高亮行）可读性
- [x] K5 hover / 禁用反馈不丢（交互反馈硬规则）

## 阶段记账

- 实测测试数：**553 绿**（186 lib + 353 main + 11 genlog + 3 keygen；基线 548 + 5 新锁）。**验证方式**：主树三件套先绿后，并行会话在本地 danqing 改 `edge_resize.rs`（在途半成品）打断 patch 模式构建 → 按家法改在隔离 worktree（HEAD `9235fab` + 本模块三文件，钉版 danqing `e96d9f7c`）复验 `--locked` 全绿 + clippy 0 + fmt 过。
- review：**APPROVE，零 Critical / 零 Required**（五轴，2026-12-14）。Optional 1：算符六钮双底态标签可改状态绑定（`if selected { on_accent } else { WHITE }`）以收掉白字例外——spec 已裁例外，本轮不改，留待裁。FYI：`accent_ink` 缓存字段在 pick_list/analysis_panel 双份同形（与既有主题缓存模式一致，不抽象）；页签守卫为粗粒度（局限已注释，精观感归 K1）；settings.rs 行数大为既有欠账，本模块抽 2 个可测单点未加剧。
- code-simplify：三份逐字同形 `label` 闭包收成模块级 `accent_label`（行为零变化，测试零改动 553 绿）。判收口。
- 人工验收：**2026-12-14 用户实机 K 组五条全过**（双主题，零缺陷回填），acceptance-pending / spec 已回填。
- 提交：**待用户点头**；按路径 7 件（3 源文件 + SPEC/plan/todo + acceptance）。`Cargo.lock` 现为干净态（并行会话 `243edcf` 复钉后无 path 残留），本模块零 lock 改动，提交前再核 `git status` 即可。**注意**：HEAD 已被并行会话推进 `9235fab` → `243edcf`（live-tail-liveness 563 绿基线），提交前按新 HEAD 复跑三件套（本模块 +5 锁，预期 568）。
