# Plan：LogLens 图标补全与交互反馈（loglens-adoption）

Source spec: `../danqing/docs/specs/SPEC-loglens-adoption-2026-12-15.md`
所属能力地图：`../danqing/docs/specs/capability-map-ui-enrich-v2-2026-12-15.md` → module `loglens-adoption`
状态：**implemented**（2026-12-15；T0–T7 全过；三件套 607 passed / 3 ignored；W1–W3 人工走查待用户）
五阶段：spec ✅（已批 2026-12-15）→ **plan（本文件）→ build（TDD red→green）→ review（变异验证）→ code-simplify**

## Overview

把 LogLens 的将就字形（`⚙ 设置`、`← 换个字段`、`↻ 重跑`、表格行首 `+`/`-`）换成框架 `IconKind` 掩码；给底栏 / 表头 / 过滤栏纯文字入口、Warn toast 补图标 + hover/pressed/Pointer + press→release 反馈；补齐分析面板 / RowList / 直方图 / 设置卡自绘 `SubmitInput`、`Link` 的按压态与手型；只动表现层，不改业务逻辑与 `Msg` 语义。

## Architecture Decisions

- **图标绘制单点**：新增产品侧内部 helper（`src/ui_kit.rs`，新文件带 `//! @author 十四叔` + `//! @date`）：`paint_icon(rects, texts, theme, kind, rect, color)` + `hover_bg(theme)` / `pressed_bg(theme)` / `pressed_over(hover, theme)`；其余模块只调 helper，不重复拼 `Icon::themed(...).paint(...)`。`Icon` 走 `danqing::widget::{Icon, IconKind, Widget}`，颜色全部 `Theme` token 派生。
- **反馈口径**：按钮类入口统一「按下记锚点 → 区内抬起才触发 → 拖出/离窗复位」；既有立即手势（行选中、文本选区、滚动条拖拽、列宽/换位拖拽）保持。hover 底走派生 `hover_bg = text_primary@0.10`，pressed 底 `pressed_bg = text_primary@0.18`；已有 hover 底（`surface_variant` / `accent` 填充）保留，pressed 在其上 `lerp(text_primary, 0.18)` 再压一档（`Color::lerp` 两主题可辨）。
- **toast 不换底**：保留不透明 `background()` 底色（暗色 `surface_variant` 是半透明 token，直接换底会透底），hover/pressed 用圆角叠层；右侧加 `Close` 12px 关闭 affordance。
- **依赖**：danqing `origin/dev` 已含 `bb24885`（68 枚图标 + 公开 `Icon`）；`cargo update -p danqing` 钉 lock；`Cargo.toml` 保持纯 git 依赖，无框架代码改动。
- **工作树基线**：danqing-log `dev` 已干净（theme-segmented 已提交 `c7..` 系列）；danqing 侧只提交本模块 spec，不碰既有未跟踪 docs 与 `Cargo.lock`。

## Task List

### Phase 1: 基础与底栏
- [x] T0 依赖钉 rev + 基线（`cargo update -p danqing` 钉 `bb24885f`；三件套记录基线）
- [x] T1 反馈 helper（`src/ui_kit.rs`）+ 底栏四入口图标/三态/手型/release 触发（`src/view.rs`）

### Checkpoint A
- [ ] T0/T1 三件套绿；底栏既有行为测试全绿

### Phase 2: 表格区与侧栏
- [x] T2 表头 `列…` + 过滤栏 `字段…` + 展开标识 chevron（`src/view.rs`）
- [x] T3 分析面板动作行图标/pressed/Pointer（`src/analysis_panel.rs`）
- [x] T4 RowList + 直方图 pressed/Pointer/release（`src/pick_list.rs`、`src/histogram.rs`）

### Checkpoint B
- [x] T2/T3/T4 三件套绿；既有业务测试零回退

### Phase 3: 浮层与设置卡
- [x] T5 Warn toast 关闭图标 + hover/pressed 叠层 + Pointer + release 关闭（`src/toast.rs` + `tests.rs` 整树锁）
- [x] T6 设置卡 `SubmitInput` / `Link` pressed + Pointer + release（`src/settings.rs`）

### Checkpoint C
- [x] T5/T6 三件套全绿；`cargo run` 可编译（人工走查交用户）

### Phase 4: 收口
- [x] T7 review 变异验证（≥5 组）+ code-simplify + spec/todo 回填 + 交付记账

## Risks and Mitigations

| Risk | Impact | Mitigation |
|---|---|---|
| 底栏/列…/字段… 改 press→release 破坏既有 press-only 测试 | 中 | 按 spec 同步改测试；新增 press-only 不发 / release-inside 发 / 拖出不发三态锁 |
| 图标+间距使底栏/动作行/toast 变宽导致窄窗布局重叠 | 中 | 几何同源（icon+gap+text measure 单点）；既有不重叠/让位/宽上限测试复核；新增不重叠守卫 |
| 展开标识换图标触旧 ASCII 守卫 | 低 | 替换为图标掩码锁（ChevronRight/ChevronDown 两态）+ 不再画 ASCII glyph 断言 |
| 暗色主题半透明 token 误用于不透明底 | 中 | toast 用叠层不换底；pressed 用 `lerp(text_primary, 0.18)` 显式派生；双主题断言 |
| `CursorLeft` 未清 pressed 导致粘滞 | 低 | 每个自绘面加 CursorLeft 复位测试 |
| 新增 helper 模块未被使用/未挂 mod | 低 | `main.rs` 加 `mod ui_kit;`；clippy `-D warnings` 兜底 |
