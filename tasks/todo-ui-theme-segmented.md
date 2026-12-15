# Todo: UI 跟进·theme-segmented

- @author 十四叔
- @date 2026/12/15
- spec：`docs/specs/SPEC-ui-theme-segmented.md` ｜ plan：`tasks/plan-ui-theme-segmented.md`

## 任务

- [x] T1 settings.rs：`SegmentedControl` 替 `Dropdown`；`theme_selector()`（两段取自 `AppTheme::options()` + bind + bind_theme + on_change(Msg::SelectTheme)）+ `theme_row()`（主题标签行，自然宽）；`general_content` 换挂；注释清旧
- [x] T2 main.rs / tests.rs：清旧「主题下拉」措辞（零逻辑改动）
- [x] T3 新锁 4 条 + A/B 精确红 + 三件套（基线 585，实测 **589 绿**）
- [x] T4 review + code-simplify + 记账（spec 实现记/人工验收节、todo、acceptance-pending P 组）

## 新锁与 A/B 记录

| 锁 | 抓什么 | A/B |
|---|---|---|
| `theme_selector_emits_select_theme_for_both_segments` | 两段点击/键盘产出恰一条 `SelectTheme(0/1)`；点当前段零消息 | 摘 `.on_change(Msg::SelectTheme)` **精确红**（点深色得 `[]` 非 `[1]`） |
| `theme_selector_active_and_colors_follow_app_theme` | 构造浅色/sync 暗色：选中段在第二段、暗 accent 填充、浅 accent 零残留（反向同验） | 摘 `.bind_theme` **精确红**（暗色下须画暗色 accent 选中段）；摘 `.bind` **精确红**（暗色应选中第二段，实得 x=2.0 第一段） |
| `theme_selector_fits_general_content_row` | 主题行自然宽 ≤ `content_width()`；整页自然高 ≤ `PANEL_CONTENT_H` | 临时加 400 宽假子件 **精确红**（552 > 312） |
| `select_theme_msg_still_persists_config_mode_format` | `SelectTheme(1/0)` 落盘仍写 `mode = "dark"/"light"` | 摘 `self.save_config()` **精确红**（config.toml NotFound） |
| `theme_selector_height_is_pinned_to_30` | 分段高 30 / 选中填充高 26（验收反馈：36 太大、24 太紧 → 对照参考图定 30；框架 Switch 轨道 20 私有，锁只钉 literal 尺寸） | 摘 `.height(THEME_SEGMENT_HEIGHT)` **精确红**（36 ≠ 30） |

## 人工验收（2026-12-15 用户实机，双主题）—— ✅ 全过

- [x] P1 设置常规页：「主题」为「浅色 / 深色」两段并排，选中段 accent 填充，无下拉箭头/弹层
- [x] P2 点击另一段：主题立刻切换（清屏色/标题栏/卡片），重启保持；`config.toml` 仍写 `mode = "light"|"dark"`
- [x] P3 暗色配置启动：初始选中「深色」
- [x] P4 交互反馈：hover 另一段提亮、点击定焦可见焦点环、`←/→` 可切换、`Esc` 仍关设置卡（硬规则）
- [x] P5 布局：主题行与「显示级别侧栏」开关对齐不溢出、不挤高卡片；分段高 30 / 选中填充 26 与开关轨道 20 比例协调
- [x] P6 双主题回归眼：两状态文字/选中段对比可辨，页签/阴影/弹层照旧

## 阶段记账

- 实测测试数：**590 绿**（186 lib + 390 main + 11 genlog + 3 keygen；基线 585 + 4 初始新锁 + 1 验收补锁）。clippy 0 / fmt 过。改动面 = `settings.rs`（控件替换 + 高度协调）+ `main.rs`/`tests.rs`/`config.rs`（注释清扫）+ 文档族；`config.rs` 零逻辑改动。
- 验收中缺陷修复（2026-12-15）：主题分段默认高 36 与侧栏 Switch 轨道 20 大小不协调 → 先试 `.height(24)`（选中填充 20）用户复验「太紧」→ 对照参考图定 `.height(30)`（选中填充 26，比开关略高一档、上下留呼吸空间）；A/B 摘 `.height` 精确红 36≠30；补锁 1 条。
- review（五轴）：**APPROVE，零 Critical / 零 Required**。FYI×2：主题行自然宽实测 152 vs 旧 Dropdown 120 → 观感交 P5 实机；锁 3 整页高度断言与既有 `panel_contents_fit_fixed_height` 重叠（双保险保留）。
- 提交后 review 复核（双路）：安全审计 **PASS**；代码评审 **REQUEST CHANGES 1 Required**（`config.rs` 三处「Dropdown 用」旧注释）→ 已修并同轮清 Optional/Nit（补锁改名 + 注释说明 literal 钉法、去重复断言、spec 笔误 `total_w=108`）；复验 590 绿 / clippy 0 / fmt 过。
- code-simplify：`theme_selector`/`theme_row` 拆分即为锁可测点，无进一步可删分支；判收口（行为零变化）。
- 人工验收：**2026-12-15 用户实机 P1–P6 全过**（首跑尺寸反馈两轮处理：36→24→30；`tools/run-log-dev.bat`；`tasks/acceptance-pending.md` P 组已勾齐）。
- 提交：**用户 2026-12-15「go」授权**。按路径 7 件（`settings.rs`/`main.rs`/`tests.rs` + SPEC/plan/todo + acceptance P 组；并行会话的 `docs/intent/loglens-first-sale-30d-2026-11-17.md` 不混入）。`Cargo.lock` 零改动。**共写文件纪律**：`settings.rs`/`main.rs`/`tests.rs` 按路径 add + push 前无 patch worktree `--locked` 复验。
