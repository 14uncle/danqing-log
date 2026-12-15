# Plan: UI 跟进·theme-segmented

- @author 十四叔
- @date 2026/12/15
- spec：`docs/specs/SPEC-ui-theme-segmented.md`（已批准：Q1 留 `AppTheme::options()` 作段标签同源 / Q2 自然宽 / Q3 不加图标）
- 性质：纯控件替换；动 `settings.rs`（主）+ `main.rs`/`tests.rs`（注释清扫）+ 文档

## 关键设计

1. **`theme_selector() -> SegmentedControl`**（`settings.rs`）：
   - `SegmentedControl::themed(&LightTheme)`，按 `AppTheme::options()` 迭代 `.segment(label)` 建两段（顺序 = index 0/1 = `light/dark`）；
   - `.bind(|app: &LogApp| app.theme.index())` + `.bind_theme(|app: &LogApp| app.theme.theme())` + `.on_change(Msg::SelectTheme)`；
   - 构造态烘浅色：两绑定缺一不可（漏 bind → 暗色启动选中错段；漏 bind_theme → 切主题颜色停旧色）。
2. **`theme_row()`**：保留 `Row[Text("主题"), 控件]` gap 8 cross_center；撤 `.width(120.0)`（框架无 width 设置器，取自然宽）；`general_content` 改挂 `theme_row()`。
3. **零新消息**：`Msg::SelectTheme(usize)` 臂（`AppTheme::from_index` + 清屏色 + `save_config`）一字不动；`config.toml` `mode = "light"|"dark"` 格式不变。
4. **旧文字清扫**：`main.rs` Msg 注释 / 模态门禁说明（主题下拉→主题分段，且删「卡内下拉展开按 Esc 先收下拉」过期段）；`settings.rs` 函注释与 `histogram_switch` 引用；`tests.rs` 测试说明与样例行名。

## 任务分解

- **T1** `settings.rs`：`SegmentedControl` 导入替 `Dropdown`；`theme_dropdown` → `theme_selector` + `theme_row`；`general_content` 换挂；注释清旧。
- **T2** `main.rs` / `tests.rs`：清旧「下拉」措辞（零逻辑改动；`SelectTheme(usize)` 定义与臂保持）。
- **T3** 新锁 4 条（见下表）+ A/B 精确红 + 全量验证（基线 585，预期 589）/ clippy 0 / fmt 过。
- **T4** review + code-simplify + 记账（spec 实现记/人工验收节、todo、acceptance-pending P 组）。

## 计划核实（事实，非估计）

1. `SegmentedControl` 导出路径 `danqing::widget::SegmentedControl`（`widget/form/mod.rs` pub use + `pub mod widget`）；API 见 spec 已核实事实 1；无 `.width()`；默认高 `theme.control_height()` 与 `Dropdown` 同值（抽屉布局高度不变，`panel_contents_fit_fixed_height` 应照绿）。
2. `SegmentedControl::event` 左键按下仅在 `segment_at` 命中时 `select(i)`；`select` 仅 `changed` 才发 `on_change`；`←/→` 走 `move_active` 同 `select`；`Enter/Space` 重发当前段。测试按 `layout` 返回宽等分算两段中心。
3. `Dropdown` 在 `settings.rs` 仅 `theme_dropdown` 一处使用（导入可撤）；`AppTheme::options()` 仅该处消费（本 plan 改作段标签同源，保留）。
4. 宽度：段宽 = 最大标签宽 + `spacing_md*2`（两段等分），自然总宽远小于 `content_width()`（312）；用 `general_content` 实量断言。
5. 配置兼容：`config.rs` 已有 light/dark 读写容错测试；补一条 `Msg::SelectTheme(1)` 落盘实写锁。
6. 共写文件纪律：`settings.rs`（主）/`main.rs`（注释）按路径 add + push 前无 patch worktree `--locked` 复验。

## 新锁设计（4 条）

| 锁 | 断言 | A/B |
|---|---|---|
| `theme_selector_emits_select_theme_for_both_segments` | 点击第二段 → 恰一条 `SelectTheme(1)`、点第一段 → `SelectTheme(0)`、重复点当前段零消息；`←/→` 键同款 | 段序反/换 Msg/漏 on_change 即红 |
| `theme_selector_active_and_colors_follow_app_theme` | 构造浅色、sync 暗色应用：选中 accent 填充落在第二段且为暗色 accent、浅色 accent 零残留；反向同验 | 漏 `bind` 选中错段 / 漏 `bind_theme` 旧色残留即红 |
| `theme_selector_fits_general_content_row` | `general_content` 在 `content_width()` 约束下布局：主题行宽 ≤ `content_width()`，整页高度过 `panel_contents_fit_fixed_height` | 控件溢出/撑高即红 |
| `select_theme_msg_still_persists_config_mode_format` | `Msg::SelectTheme(1)` 后临时 config 文件含 `mode = "dark"`；回 `SelectTheme(0)` 含 `mode = "light"` | 改值格式/漏 save 即红 |

## 风险与边界

- 自然宽改变设置页视觉句柄大小（原 120 固定）——以实际布局守卫兜底，实机观感由 P 组验收。
- `SegmentedControl` 点击定焦后 `←/→` 可切；未持焦时箭头仍按应用层逻辑（设置卡模态门禁已吞），不回归。
- 不碰付费门控、引擎、config 格式；不新增 Msg。
