# Spec: UI 跟进·theme-segmented（模块 spec）— V1

- @author 十四叔
- @date 2026/12/15
- 状态：proposed（待用户批准）
- 上游：`docs/specs/capability-map.md`（UI 丰富化跟进 V1，已批准）模块 `theme-segmented`——**地图最后一棒**
- 性质：**纯控件替换**——设置常规页主题切换由 `Dropdown`（弹层下拉）换成框架 `SegmentedControl`（深/浅两段常显分段）；`Msg::SelectTheme(usize)` / `AppTheme` 索引映射 / `config.toml` 值格式全不动

## Objective

设置卡「常规」页的「主题」一行改用 `SegmentedControl`：两段「浅色 / 深色」常显并排，选中段 accent 填充；点击/键盘直接切换（无需再打开弹层），沿用既有 `Msg::SelectTheme(usize)` → `AppTheme::from_index` → `save_config()` 通路。

## 已核实事实（侦察所得）

1. **框架组件**（`danqing/src/widget/form/segmented.rs`，经 `danqing::widget::SegmentedControl` 导出）：
   - 构造/配置：`new()`/`themed(theme)`、`.segment(label)`、`.segment_icon(IconKind)`、`.active(usize)`、`.height(f32)`、`.disabled_segment(idx)`、`.bind(fn(&S)->usize)`（每帧读选中下标）、`.bind_theme(fn(&S)->T)`（每帧重取颜色）、`.on_change(fn(usize)->M)`（点击/键盘移动选中产消息）；
   - **无 `.width()` 设置器**：段宽 = 最大段文案实测宽 + `pad_x*2`（`pad_x = theme.spacing_md`），各段等分；高度默认 `theme.control_height()`（与 `Dropdown` 默认高同值）；
   - 事件：左键点在段上调用 `select(i)`（**仅变化时**发 `on_change`；点当前段无消息）；`←/→` 移动选中（环绕、跳禁用）并发消息；`Enter/Space` 重发当前段；`focusable = true` 且 `hit_area = Some(self.area)`（点击定焦，键盘可用）；
   - 反馈（满足 2026-12-07 交互反馈硬规则）：hover 提亮段底（`surface`）、选中段 accent 填充 + `on_accent` 文字、焦点虚线环、禁用压淡；颜色全部来自 `Theme` token（`surface_variant` / `surface` / `accent` / `on_accent` / `text_primary`）。
2. **产品现状**：
   - `src/settings.rs:1459` `theme_dropdown()` = `Row[Text("主题"), Dropdown::new(AppTheme::options()).width(120).bind_selected(|app| app.theme.index()).bind_theme(|app| app.theme.theme()).on_select(Msg::SelectTheme)]`，由 `general_content()`（`Column` gap 16 cross_center）挂在常规页；`Dropdown` 在 `settings.rs` 仅此一处使用（导入可撤）；
   - `Msg::SelectTheme(usize)`（`main.rs:717`）→ 臂（`main.rs:1682`）`self.theme = AppTheme::from_index(idx); window_sender.set_clear_color(...); self.save_config();` —— 通路零改动可复用；
   - `src/config.rs:106` `AppTheme { Light, Dark }`：`index()`（Light=0/Dark=1）、`from_index()`、`options() -> ["浅色","深色"]`、`config.toml` 落盘 `[theme] mode = "light"|"dark"`；缺键默认 Light、注释/无空格容错已有配置测试锁；
   - 既有布局守卫：`panel_contents_fit_fixed_height`（各页自然高 ≤ `PANEL_CONTENT_H`）、`settings_tabs_with_icons_fit_content_width` 先例；`settings_card_background_follows_theme_switch` / `settings_card_tabs_follow_theme_switch` 守主题绑定。
3. **旧文字落点（清旧文字清单）**：`main.rs` 注释「主题下拉」（Msg 注释/设置卡模态说明）、`settings.rs` 注释「与 `theme_dropdown` 同法」；替换后统一改称「主题分段 / 主题切换分段控件」。`Msg` 注释里「展开/收起/键盘导航/点外关闭均由 `Dropdown` 自管」整段过期须改写。
4. **键盘/模态**：设置卡为模态；`Esc` 由 `app_key_filter` 先走 `CloseSettings`（不依赖控件弹层）；焦点在分段控件上时 `←/→` 由控件消费并发 `SelectTheme`，不会被应用层导航截走。替换掉 Dropdown 弹层后不再有「设置卡内展开弹层」态（旧注释同批更正）。
5. **测试基线 585 绿**（2026-12-15 实测）；现有锁没有一条直接钉「主题选择控件」本身（只钉卡片背景/页签色随主题走）。

## 采纳清单

### A. 设置常规页主题控件换成 SegmentedControl

| 项 | 落地 |
|---|---|
| 控件 | `SegmentedControl::new()`（或 `.themed(&LightTheme)`）+ 两段「浅色」「深色」 |
| 标签源 | 段文案/顺序取自 `AppTheme::options()`（与 `index()`/`from_index()` 同序：0=浅色, 1=深色），不另抄一份 |
| 状态绑定 | `.bind(\|app: &LogApp\| app.theme.index())` + `.bind_theme(\|app: &LogApp\| app.theme.theme())`——两件都挂（构造态烘浅色；漏 `bind` 暗色启动选中错段，漏 `bind_theme` 切主题颜色停旧色） |
| 消息 | `.on_change(Msg::SelectTheme)`（既有 Msg，零新臂） |
| 行布局 | 保留 `Row[Text("主题"), 控件]` gap 8 cross_center；撤 `.width(120.0)`，改由控件自然宽（两段等宽）；宽度必须 ≤ `content_width()` |
| 清理 | 删 `theme_dropdown` 函数与 `Dropdown` 导入；函数更名 `theme_selector()`（或同义名）；`main.rs`/`settings.rs` 旧「下拉」措辞清扫 |
| 不动 | `Msg::SelectTheme(usize)`、`AppTheme::{index,from_index}`、`config.toml` 格式（`mode = "light"/"dark"`）、`save_config()`、清屏色切换 |

### B. 行为契约（全部沿用既有，不新开）

- 点击「深色」→ 恰一条 `Msg::SelectTheme(1)` → 主题即时变暗 + `config.toml` 写 `mode = "dark"`；点「浅色」→ `SelectTheme(0)` → `mode = "light"`；点当前已选段不产消息。
- 暗色配置启动：分段控件初始选中「深色」（`bind` 生效）；切主题后选中段与颜色每帧跟随。
- 键盘：控件持焦后 `←/→` 切换主题并发同款消息；`Esc` 仍整卡关闭。
- 反馈：hover/选中/焦点/禁用全部由框架组件自带（不另画），双主题可辨。

**不做（附理由）**：自定义主题分段控件（有组件用组件）；「跟随系统」第三段（config 值域无此项，地图边界）；给段加图标（文字「浅色/深色」已自明，避免硬凑 `IconKind`）；动其他设置项/其他控件；改 `config.toml` 值格式。

## Testing Strategy

- **新锁（≥3，全部走真实控件行为，不 grep 源码）**：
  1. `theme_selector_emits_select_theme_for_both_segments` —— 点击「深色」段中心恰产 `Msg::SelectTheme(1)`、点「浅色」段恰产 `SelectTheme(0)`、点当前段零消息；键盘 `←/→` 产同款消息。A/B：段序反 / `on_change` 换 Msg / 漏绑定即红；
  2. `theme_selector_active_and_colors_follow_app_theme` —— 构造用暗色、`sync` 用浅色应用（及反向）：paint 出的选中段填充 = 当前主题 `accent`、旧主题 `accent` 零残留（漏 `bind` 选中错段 / 漏 `bind_theme` 停旧色即红）；
  3. `theme_selector_fits_general_content_row` —— `general_content` / 设置卡在 `content_width()` 约束下布局：主题行宽 ≤ `content_width()`、`panel_contents_fit_fixed_height` 照绿（自然宽超限或高度变即红）。
- **配置兼容**：既有 `config.rs` 解析/落盘测试全绿（light/dark 值格式不变）；补一条行为锁：经 `Msg::SelectTheme(1)` 后落盘文件含 `mode = "dark"`（若既有 main 测试夹具易达；否则在 config 层锁 `AppTheme::index/from_index/options` 与值串对应不变）。
- **既有反回归**：`settings_card_background_follows_theme_switch`、`settings_card_tabs_follow_theme_switch`、`panel_contents_fit_fixed_height` 等全绿；基线 **585 绿**，最终 ≥588 预期（按实际新锁数记账）。
- **人工验收（双主题）**：记 `tasks/acceptance-pending.md` **P 组**（待 spec 批准后随 build 记账）。

## Success Criteria

1. 设置常规页「主题」= `SegmentedControl` 两段「浅色 / 深色」常显；点击/键盘可切；无 `Dropdown` 残留、旧「下拉」措辞清干净。
2. `Msg::SelectTheme(usize)` 与 `AppTheme` 索引映射、`config.toml` 格式（`mode = "light"|"dark"`）零改动；暗色启动选中「深色」，切换即保存。
3. 双主题绑定（`bind` + `bind_theme`）每帧生效；hover/选中/焦点反馈齐备（交互反馈硬规则）。
4. 常规页宽度/高度不溢出：`theme_selector_fits_general_content_row` + `panel_contents_fit_fixed_height` 绿。
5. 新锁 ≥3、A/B 精确红在案；全量 ≥585 绿、clippy 0、 fmt 过。
6. 并行会话隔离：动 `settings.rs`（主）与 `main.rs`（注释清扫；若零代码改动如实记账）+ 文档——按路径 add + push 前无 patch worktree `--locked` 复验（[[parallel-sessions-dirty-tree]]）。

## Boundaries

- **Always**：用框架 `SegmentedControl`；保留既有 `Msg::SelectTheme` / config 值格式；两绑定齐全；清旧文字；新控件先过交互反馈硬规则；双主题实机。
- **Ask first**：动框架（给 `SegmentedControl` 加 `.width()` 等）；新增主题模式（如跟随系统）。
- **Never**：自绘分段控件；改 `config.toml` 键/值；动其他设置项或付费门控边界；删除既有配置兼容测试。

## Out of Scope（Deferred）

- 系统主题跟随；主题 token/配色调整；其他 Dropdown（本仓无其他消费者）；版本号/发布链。

## Open Questions

| # | 问题 | 建议 |
|---|---|---|
| Q1 | `AppTheme::options()` 留作段标签同源还是删？ | **留**：用它迭代 `.segment(label)` 建两段，标签/顺序/index 映射单源；若认为多一层间接可删并把「浅色/深色」收进构造器（但须锁与 `index()` 同序） |
| Q2 | `SegmentedControl` 无 `.width()`：原 `Dropdown` 固定 120 宽怎么办？ | **取自然宽**（两段文案宽实测 + 内边距，远小于 `content_width()`）；用宽度守卫锁住不溢出；观感不齐再议框架加宽 API（Ask first） |
| Q3 | 段是否加图标（`segment_icon`）？ | **不加**：文字自明，主题无天然贴切 `IconKind`，不硬凑 |

## 实现记（2026-12-15，验收前）

1. **落地形态**：`settings.rs` `theme_selector() -> SegmentedControl`（两段按 `AppTheme::options()` 迭代建立，`.bind(|app| app.theme.index())` + `.bind_theme(|app| app.theme.theme())` + `.on_change(Msg::SelectTheme)`）+ `theme_row() -> impl Widget`（标签 + 分段）；`general_content` 换挂 `theme_row()`；删 `Dropdown` 导入与 `theme_dropdown` 旧函数。`AppTheme::options()` 按 Q1 保留为段标签/顺序同源。
2. **自然宽实测**：主题行自然宽 **152**（A/B 临时加 400 宽假子件时量得 552 − 400）≤ `content_width()` 312；原 `Dropdown` 固定宽 120 → 视觉稍宽 32px（观感交 P5 实机）。
3. **旧文字清扫**：`main.rs` Msg 注释/模态门禁说明改「主题分段」，删「卡内下拉展开按 Esc 先收下拉」过期说明（现常显内联控件无弹层中间态）；`settings.rs` `histogram_switch` 引用更正；`tests.rs` 模态门禁说明与键样例行名改「分段导航」。
4. **新锁 4 条全 A/B 精确红在案**：
   - `theme_selector_emits_select_theme_for_both_segments`：摘 `.on_change(Msg::SelectTheme)` → 点「深色」产 `[]` 而非 `[1]`；
   - `theme_selector_active_and_colors_follow_app_theme`：摘 `.bind_theme` → 「暗色下须画暗色 accent 选中段」红；摘 `.bind` → 「暗色应选中第二段」红（选中段 x=2.0 落第一段，total_w=108）；
   - `theme_selector_fits_general_content_row`：临时撑宽 400 → 自然宽 552 > 312 红；
   - `select_theme_msg_still_persists_config_mode_format`：摘 `self.save_config()` → config.toml NotFound 红。
5. **三件套**：**589 绿**（186 lib + 389 main + 11 genlog + 3 keygen；基线 585 + 4 新锁）/ clippy 0 / fmt 过。改动面 = `settings.rs` + `main.rs`/`tests.rs`/`config.rs`（注释清扫）+ 文档；`config.rs` 零逻辑改动。
6. **review（五轴）**：**APPROVE，零 Critical / 零 Required**。FYI×2：自然宽 152 vs 旧 120 观感差交 P5；锁 3 的整页高度断言与既有 `panel_contents_fit_fixed_height` 有重叠（保留双保险）。
7. **code-simplify**：`theme_selector`/`theme_row` 拆分即为锁可测点，无进一步可删分支；判收口（行为零变化）。
8. **验收中缺陷修复（2026-12-15 用户实机反馈）**：「主题切换 widget 和 switch 大小不协调」—— 框架 `SegmentedControl` 默认高取 `theme.control_height()` = 36，而同页「显示级别侧栏」的 `Switch` 轨道仅 20px，并排体量悬殊。先修 24 → 用户复验「太紧了，参考对照图」→ 定 **30**：`theme_selector` 固定 `.height(THEME_SEGMENT_HEIGHT)` = 30（选中填充内缩 2px×2 后高 26，比开关 20 略高一档且留足上下呼吸空间），不动框架。补锁 `theme_selector_height_is_pinned_to_30`（A/B：摘 `.height` → 36 ≠ 30 精确红）；实测 **590 绿**（+1 锁）。
9. **提交后 review 复核（2026-12-15，双路）**：Required 1 条 = `config.rs` `AppTheme::{index,from_index,options}` 三处文档注释仍写「Dropdown 用」（清旧文字复发，已改为「主题分段」现行措辞）；Optional/Nit 同轮清：验收补锁更名 `theme_selector_height_is_pinned_to_30` 并在注释写明框架 `Switch::TRACK_HEIGHT` 私有、本锁只钉 literal 尺寸（改动文档此前的 `width 108` 笔误为 `total_w=108`），去重复常量断言。复验 590 绿 / clippy 0 / fmt 过。

## 人工验收（2026-12-15 用户实机，双主题）—— ✅ 全过

清单原文 = `tasks/acceptance-pending.md` P 组。首跑反馈两条尺寸协调缺陷（默认高 36 与侧栏开关 20 大小不协调 → 24；24 太紧对照参考图 → 定 30，实现记 8），处理后复验通过。

- P1 设置常规页：「主题」显示为「浅色 / 深色」两段并排，当前主题段 accent 填充选中，无下拉箭头/弹层。
- P2 点击另一段：主题立刻切换（含清屏色/标题栏/卡片），重启后保持；`config.toml` 仍写 `mode = "light"|"dark"`。
- P3 暗色配置启动：分段初始选中「深色」。
- P4 交互反馈：hover 另一段提亮、点击定焦可见焦点环、`←/→` 可切换、`Esc` 仍关设置卡（硬规则）。
- P5 布局：主题行与「显示级别侧栏」开关对齐不溢出、不挤高卡片（分段高 30 / 选中填充 26，与开关轨道 20 比例协调）。
- P6 双主题回归眼：两个状态下卡片文字/选中段对比可辨，页签/阴影/弹层照旧。
