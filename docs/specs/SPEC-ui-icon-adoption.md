# Spec: UI 跟进·icon-adoption（模块 spec）— V1

- @author 十四叔
- @date 2026/12/14
- 状态：proposed（待用户批准）
- 上游：`docs/specs/capability-map.md`（UI 丰富化跟进 V1，已批准）模块 `icon-adoption`
- 性质：**纯视觉采纳模块**——零行为语义改动（命中区/文案/门控不变，除图标参与布局导致的宽度增长需过既有守卫）

## Objective

把复钉后新可用的图标与 accent 前景 token 真正用到 LogLens 界面：① 框架按钮 icon+文字（`Button::icon`）；② 设置卡页签图标（`Tabs::tab_icon`）；③ accent 底前景统一走 `Theme::on_accent()`（替换 13 处硬编码白字，修暗色主题亮 accent 底的可读性）。改动面 = `settings.rs`（+`pick_list.rs`/`analysis_panel.rs` 各一处着色）。

## 已核实事实（侦察所得）

1. **框架 API**：`Button::icon(IconKind)` 图标参与布局（宽 = 图标 + 间距 + 字），禁用随标签压淡、加载时一起隐藏只留脉冲；图标色默认 `theme.on_accent()`（默认按钮底 = `theme.accent()`，故适用），ghost 底需显式 `icon_color`/`bind_icon_color`。`Tabs::tab_icon(IconKind)` 颜色自动跟随页签文字四态。`Theme::on_accent()` = 白对 accent 过 AA 用白、否则退页面底色当墨水，有 WCAG AA 回归锁。
2. **产品按钮盘点**：全仓 `Button::new` 0 次；框架 `Button::themed` **13 个构造点全在 settings.rs**（导出格式三钮 / 恢复默认 / 删除 / 六枚时间步进 / 加源… / 移除 / 退出合并|返回合并 / 算符六钮 / 激活 / 获取付费层 / 已有 key？去激活）。`view.rs` 底栏（合并…/会话/导出…/设置）、表头（列…）、过滤栏（字段…）共 6 个是**自绘纯文字钮**；settings.rs 另有 4 个自绘提交钮（过滤/保存当前/设偏移/设时区）。
3. **`IconKind::id()`/`mask()` 是 `pub(crate)`** → 产品自绘通路不可直接画掩码；自绘按钮图标化需框架 delta（公开掩码或重构为 widget）→ 见 Open Q1。
4. **Tabs**：全仓仅设置卡一处，四页签（常规/快捷键/许可/关于），零 `.tab_icon` 调用。
5. **accent 底前景**：`Theme::on_accent` 产品内 0 使用；硬编码 `Color::WHITE` 共 13 处（settings.rs 十处 + `pick_list.rs:226` 高亮行文字 + `analysis_panel.rs:304-305` hover 行文字）。`pick_list.rs:223-225` 旧注释「主题无 on-accent token」已过期，本模块顺手清（家法：改决定清旧文字）。
6. **`CheckboxColors::on_accent(accent)` 是反白样式**（白盒 + accent 勾），不是 accent 前景墨水，`Theme::on_accent` 不适用——原样保留。
7. 产品源码零 IconKind/IconButton/Icon 使用 = 零起点。

## 采纳清单

### A. 框架按钮 icon+文字（settings.rs，全为 accent 底 + 白字 → 白字改 `on_accent`）

| 按钮 | IconKind | 备注 |
|---|---|---|
| 恢复默认 | `Retry` | 复位语义 |
| 删除 | `Trash` | 会话弹层 |
| 加源… | `Plus` | 合并源弹层 |
| 移除 | `Trash` | 合并源弹层 |
| 退出合并 | `Logout` | 随态文案；「返回合并」用 `Back` |
| 激活 | `Check` | 许可页 |
| 获取付费层 / 购买中… | `Star` | 购买中态由 Button loading 接管（本模块只加图标） |
| 已有 key？去激活 | `Key` | 升级提示对话框 |

**不图标化（附理由，家法「不硬凑」）**：导出格式三钮（原始行/JSON 美化/CSV——三词并列且短，图标无区分度）；算符六钮（`= * >= <= > <` 符号即语义）；±时间步进六钮（± 语义写死在文案，配箭头反而歧义）；4 个自绘提交钮（非框架 Button，见 Open Q1）。

### B. 设置卡页签 icon（`Tabs::tab_icon`）

| 页签 | IconKind |
|---|---|
| 常规 | `Settings` |
| 快捷键 | `List`（备选 `Tips`，见 Open Q2） |
| 许可 | `Key` |
| 关于 | `Info` |

### C. accent 底前景 → `Theme::on_accent()`

- settings.rs：许可页 `激活` / `获取付费层`、升级提示两钮、`format_btn` 通用标签闭包（被导出/列/会话/合并多钮复用）、`恢复默认`、`删除`、`加源…` / `移除` / `退出合并|返回合并`。
- `pick_list.rs:226`（高亮行文字）、`analysis_panel.rs:304-305`（hover 行文字）。旧注释同步更新。
- **保留白色的例外（写明理由）**：算符六钮（双底态：选中 accent / 未选 `text_secondary`，单色标签无法两态都对）、时间步进六钮（`text_secondary` 底）、`CheckboxColors` 反白样式。
- 着色实现走每帧主题绑定（`bind_color`/`bind_theme`），不得构造期烘死（既有教训：构造值颜色烘死）。

## Testing Strategy

- **布局守卫复跑**：图标使按钮增宽（≈ `icon_size + spacing_xs` ≈ 20px/钮），既有守卫 `merge_time_edit_row_fits_card_width`（312px 卡宽）与设置卡 `PANEL_CONTENT_H` 家族必须全绿；越界则收 padding 或调整排布（不许删守卫）。
- **新锁（≥3）**：① accent 底标签色 == `theme.on_accent()`（明暗双主题各断言一处，先 Proof-It 摘绑定精确红）；② 页签图标参与宽度/不越设置卡（或复用框架既有 `vector_icon_grows_title_width` 的产品级守卫）；③ 旧注释替换处无残留（grep 型断言可选，不强求）。
- 基线 **548 绿**（2026-12-14 实测），测试断言不得为凑绿而松弛。
- 双主题人工验收（on_accent 的观感差异主要在暗色亮 accent 场景）。

## Success Criteria

1. A/B/C 清单逐项落地；未列入的按钮保持纯文字（不硬凑）。
2. accent 底前景硬编码白字在清单点位清零；例外点位与理由记档。
3. 新增回归锁 ≥3，全量测试 ≥548 绿、clippy 0、fmt 过。
4. 人工验收（双主题）：按钮图标对位/垂直居中、hover/禁用反馈不丢（2026-12-07 交互反馈硬规则）、页签四态图标色跟随、暗色主题 accent 前景可读。
5. 并行会话隔离：只动 settings.rs / pick_list.rs / analysis_panel.rs 与新增文档；`view.rs`/`main.rs` 不碰（并行会话在途）。

## Boundaries

- **Always**：图标只用 `IconKind`；每个改动元素过交互反馈硬规则；改组件顺手清旧注释/旧文案；机器锁 + 双主题实机验收。
- **Ask first**：要动框架（公开掩码 / 改 widget）；要碰 `view.rs`/`main.rs`；布局守卫需改判据（而非收 padding）。
- **Never**：改门控/文案/命中几何语义（图标仅参与各自按钮布局）；自绘新图标；静默跳过守卫。

## Out of Scope（Deferred）

- view.rs 6 个自绘文字钮 + settings.rs 4 个自绘提交钮的图标化（需框架 delta，见 Open Q1）。
- 下一模块 `interaction-states`（禁用/加载态）、`visual-depth`（软阴影）、`context-menus`、`empty-state`、`theme-segmented`。
- 版本号/发布链。

## 实现记（2026-12-14，与 spec 的分叉）

1. **退出合并 toggle 不配图标**（spec 表列 退出合并=`Logout` / 返回合并=`Back`）：`Button::icon` 是静态值、框架无 `bind_icon`，随态文案（Text::bind）配一枚固定图标会在另一态读错语义 → 按「不硬凑」保持纯文字，代码注释与验收 K3 均已注明。
2. 页签布局守卫局限：`Tabs::layout` 撑满约束（量不到自然宽）、页签几何字段私有、`glyph_clips` 的 cmax 是无裁剪哨兵 → 产品层只能守「墨迹起点不越内容右缘」（`settings_card_glyphs_start_within_content_width`）；精观感归人工 K1，图标宽度契约由框架锁 `vector_icon_grows_title_width` 承担。
3. 落地锁 5 条（宽守卫 ×2 + 墨迹起点 + accent 墨迹双主题 + pick_list 墨迹），A/B 两处精确红；全量 553 绿。

## 人工验收（2026-12-14 用户实机，双主题）—— ✅ 全过

清单原文 = `tasks/acceptance-pending.md` K 组（K1 页签图标 / K2 许可页两钮 / K3 合并弹层三钮 / K4 列管理·会话弹层 / K5 暗色 accent 前景），五条一次全过，零缺陷回填。K3 验收含实现记①的偏差现场确认：「退出合并」保持纯文字。

## Open Questions

| # | 问题 | 建议 |
|---|---|---|
| Q1 | 自绘文字钮（底栏导出/设置/会话/合并、表头列…、过滤栏字段… + 4 个提交钮）本轮图标化吗？需先动框架（`IconKind::id/mask` 公开或重构为 widget），属跨仓 delta | **本轮不做**，按地图范围收口；另立 mini-delta 再议 |
| Q2 | 快捷键页签图标 `List` 还是 `Tips`？ | `List`（快捷键 = 清单） |
| Q3 | 获取付费层用 `Star`（`Key` 留给激活语义）？ | `Star` |
