# TODO：LogLens 图标补全与交互反馈（loglens-adoption）

Source spec: `../danqing/docs/specs/SPEC-loglens-adoption-2026-12-15.md` · Plan: `tasks/plan-loglens-adoption.md`
所属能力地图：`../danqing/docs/specs/capability-map-ui-enrich-v2-2026-12-15.md` → module `loglens-adoption`
状态：**implemented**（2026-12-15；T0–T7 全过；三件套 607 passed / 3 ignored；W1–W3 人工走查待用户）
五阶段：spec ✅（已批）→ **plan（本文件）→ build（TDD red→green）→ review（变异验证）→ code-simplify**

---

### T0 依赖钉 rev + 基线

**Description：** danqing-log 当前 `Cargo.lock` 钉 danqing `6c46c7e`；`cargo update -p danqing` 钉已 push 的 `bb24885f`（68 枚掩码 + 公开 `Icon`/`IconKind`）；跑三件套记录基线。

**Acceptance：**
- [x] `Cargo.lock` 钉 `git+https://github.com/14uncle/danqing#bb24885fb95677c42e4c2c771f4ca33ed318d381`；`Cargo.toml` 不动；无 `.cargo/config.toml` patch
- [x] 基线三件套结果记录（fmt check 过 / clippy 0 / test 590 passed：186 lib + 390 main + 11 genlog + 3 keygen）
- [x] 工作树干净、只含本任务 `Cargo.lock` 改动

**状态：** ✅ 完成（2026-12-15；`cargo update -p danqing --offline` 钉 `bb24885f`；基线 590 绿）
**Verification：** `cargo update -p danqing`；`cargo fmt --check` + `cargo clippy --all-targets -- -D warnings` + `cargo test`
**Dependencies：** 无
**Files：** `Cargo.lock`
**Scope：** S

---

### T1 反馈 helper + 底栏四入口

**Description：** 新增 `src/ui_kit.rs`（`paint_icon` / `hover_bg` / `pressed_bg` / `pressed_over` 单点）；`src/view.rs` 底栏四入口（`合并…`→`Merge`、`会话`→`Save`、`导出…`→`Download`/作业态 `Stop`、`设置`→`Settings` 替换 `⚙`）图标 12px + 4px + 文字；命中宽/goal 几何含 icon+gap；hover 底 `hover_bg` + 文字 primary、pressed 底 `pressed_bg` + 文字 accent；左键 press 锚点、release-inside 发既有 Msg、拖出/离窗复位；`cursor_icon()` hover/pressed Pointer；更新角标锚点仍贴文字右缘。TDD 先红后绿。

**Acceptance：**
- [x] 底栏四入口 paint 产对应掩码（`TextBatch::icon_mask_ids` 与 `Icon::paint` 参考比对：Merge/Save/Download/Stop/Settings）；设置标签不再有 `⚙` 字符
- [x] 导出作业态图标切 `Stop`（`export_running` sync 字段）
- [x] hover 底 `hover_bg` / pressed 底 `pressed_bg` 实测绘制且互不相同；图标/文字色随态切
- [x] press-only / 拖出不发消息；release-inside 发 `OpenSettings` / `ExportEntryClicked` / `OpenSessionMenu` / `OpenMergeMenu`；右/中键不冒充
- [x] `cursor_icon()` hover/pressed → Pointer；四入口不重叠、位置计数让位不重叠
- [x] 测试红→绿记录（红灯：`BottomEntry`/`export_running`/`bottom_pressed` 缺失编译红；绿：新增 4 测全过、全量 594 passed）

**状态：** ✅ 完成（2026-12-15；`src/ui_kit.rs` 新建 + 底栏四入口图标 12px/三态底/手型/release 触发；4 条既有 press-only 测试同步 press+release）
**Verification：** `cargo test view::tests` + `cargo test`
**Dependencies：** T0
**Files：** `src/ui_kit.rs`（新）、`src/main.rs`（`mod ui_kit`）、`src/view.rs`
**Scope：** M

---

### T2 表头 `列…` + 过滤栏 `字段…` + 展开标识 chevron

**Description：** `view.rs`：表头 `列…` 改 `Columns` 12px + 4px + 文本，hover 底/pressed 底/手型/release 触发 `OpenColMenu`；列宽手柄 hover 给 `EwResize`（拖拽中保持）。`Bar` 的 `字段…` 改 `Filter` 12px + 4px + 文本，`fields_reserved`/命中同源，hover/pressed 底 + `Bar::cursor_icon` Pointer + release 触发 `OpenPicker`。展开标识退役 `GLYPH_COLLAPSED`/`GLYPH_EXPANDED`/`EXPAND_FONT_SIZE`，改 `ChevronRight`（折叠）/ `ChevronDown`（展开）14px 居中于 `EXPAND_W` 区，颜色常态 primary / hover accent / pressed `accent.lerp(text_primary, 0.18)`，press 锚点 + release-inside 发 `ToggleExpand`（不可展开行发 `Notice("本行无嵌套可展", Warn)`），手型。TDD 先红后绿。

**Acceptance：**
- [x] 列… paint 产 `Columns` 掩码；hover/pressed 底绘制；press-only 不发 `OpenColMenu`、release-inside 发、右键不发；Pointer；列名/按钮不重叠
- [x] 字段… paint 产 `Filter` 掩码；`fields_reserved` 计入图标+间距且输入区宽度同源；press-only 不发 `OpenPicker`、release-inside 发；Pointer；`CursorLeft` 复位
- [x] 展开标识两态掩码锁（ChevronRight/ChevronDown），展开列不再产 ASCII `+`/`-` 文本字形；hover/pressed 颜色锁；可展开行 release-inside 发 `ToggleExpand`，不可展开行 release-inside 发 `Notice` 且不发 `ToggleExpand`；`CursorLeft` 复位；Pointer；键盘 `←/→` 展开零回退
- [x] 手柄 hover `cursor_icon()` = `EwResize`（列拖拽中同样保持）；既有权重（手柄 > 列… > 表头体）零回退
- [x] 测试红→绿记录（红灯：`pressed_cols_btn`/`pressed_expand`/`fields_pressed`/`expand_icon_kind`/`expand_icon_rect` 缺失编译红；绿：新增 2 测全过、全量 596 passed）

**状态：** ✅ 完成（2026-12-15；列… Columns + 字段… Filter + 展开标识 ChevronRight/Down 14px；三态底 + release 触发 + 手型/EwResize；旧 ASCII 守卫改写为图标掩码锁）
**Verification：** `cargo test view::tests` + `cargo test`
**Dependencies：** T1
**Files：** `src/view.rs`
**Scope：** M

---

### T3 分析面板

**Description：** `analysis_panel.rs`：结果动作行图标化（`ArrowLeft` + 「换个字段」/ `Retry` + 「重跑」，退役 `←`/`↻` 字符）；动作行 hover 底 `hover_bg` + pressed 底 `pressed_bg` + accent 图标文字；选择器行 hover accent 填充保持、新增 pressed 填充 `accent.lerp(text_primary, 0.18)` + `accent_ink`；`CursorLeft` 清 pressed；`cursor_icon()` Pointer；release-inside 语义保持。TDD 先红后绿。

**Acceptance：**
- [x] 动作行 paint 产 `ArrowLeft` / `Retry` 掩码；显示文本不含 `←`/`↻`
- [x] 动作行 hover/pressed 底色断言；picker 行 pressed 填充≠hover 填充且用 `accent_ink`；press-only 不发、release-inside 发 `AnalysisBack`/`AnalyzeField`；拖出取消保持
- [x] `CursorLeft` 清 hover+pressed；`cursor_icon()` hover/pressed Pointer；不可点行无反馈
- [x] 既有高度预算/空态/布局测试零回退
- [x] 测试红→绿记录（红灯：`accent_pressed`/`hover_bg`/`pressed_bg`/`ACTION_*` 缺失编译红；绿：analysis_panel 13 测全过、全量 599 passed）

**状态：** ✅ 完成（2026-12-15；动作行 ArrowLeft/Retry + hover/pressed 底；picker 行 pressed 填充；CursorLeft 清 pressed；Pointer；`ui_kit::paint_icon` 去 theme 参数收口）
**Verification：** `cargo test analysis_panel` + `cargo test`
**Dependencies：** T1
**Files：** `src/analysis_panel.rs`
**Scope：** M

---

### T4 RowList + 直方图

**Description：** `pick_list.rs`：`pressed_bg` 派生色 sync 缓存；按下行画 pressed 底（高亮行 pressed 填充 `accent.lerp(text_primary, 0.18)` + `accent_ink`）；`RowList::cursor_icon()` Pointer；既有 release-inside 保持。`histogram.rs`：可点桶行 hover 底 `hover_bg` + pressed 底 `pressed_bg` + accent 文字计数；清除行 pressed 底 `active_bg.lerp(text_primary, 0.18)` + 文本 primary（保持纯文字不加图标）；左键 press 锚点 → release-inside 发 `ApplyLevelFilter`（不可点行按下仍发 `Notice` 不进 pressed 锚点）；`CursorLeft` 清 hover+pressed；`cursor_icon()` Pointer（只读/不可点不给）。TDD 先红后绿。

**Acceptance：**
- [x] RowList pressed 行填充色≠hover 填充色；高亮+pressed 组合色断言；press-only 不发、release-inside 发 on_pick 载荷；`CursorLeft` 复位；Pointer
- [x] 直方图可点桶行 hover/pressed 底断言（accent 文字保持）；清除行 pressed 底断言且保持纯文字；press-only 不发 `ApplyLevelFilter`、release-inside 发；拖出取消；不可点行按下发 `Notice` 且不发过滤；只读侧栏 `cursor_icon` None；Pointer
- [x] 既有直方图/RowList/四消费者测试零回退
- [x] 测试红→绿记录（红灯：`accent_pressed`/`clear_pressed_bg`/`cursor_icon` 缺失编译红；绿：pick_list 14 测 + histogram 20 测全过、全量 603 passed）

**状态：** ✅ 完成（2026-12-15；RowList pressed_bg/accent_pressed + Pointer；直方图桶行 hover/pressed 底 + 清除行 clear_pressed_bg + release 触发 + Pointer）
**Verification：** `cargo test pick_list` + `cargo test histogram` + `cargo test`
**Dependencies：** T1
**Files：** `src/pick_list.rs`、`src/histogram.rs`
**Scope：** M

---

## Checkpoint B

- [x] T2/T3/T4 红→绿；`cargo test` 全绿；既有业务测试零回退

---

### T5 Warn toast

**Description：** `toast.rs`：右侧 `Close` 12px affordance；`content_w`/截断预算计入 `TOAST_CLOSE_SIZE(12)+TOAST_CLOSE_GAP(8)`；新增 `hovered`/`pressed` cell 与 `hover_bg`/`pressed_bg` 叠层（**不换不透明底**）；关闭图标色 idle secondary / hover primary / pressed accent；`CursorMoved`/`CursorLeft` 维护；左键 press 锚点 → release-inside 发 `DismissNotice`（拖出/在外不发）；`cursor_icon()` visible && (hovered||pressed) Pointer。同步更新 `toast.rs` 既有 press-only 测试与 `tests.rs` 整树行为锁 `toast_gets_the_click_before_modal_popover`（press+release）。

**Acceptance：**
- [x] paint 产 `Close` 掩码（文案仍画）；截断预算与宽上限仍成立
- [x] hover 叠层 `hover_bg` / pressed 叠层 `pressed_bg` 实测绘制；关闭图标三态色断言；底色仍不透明 `background()`
- [x] press-only / 拖出不发 `DismissNotice`；release-inside 发；`CursorLeft` 复位；Pointer；隐藏时零拦截与矩形外放行保持
- [x] `tests.rs` 整树锁更新为 press+release 且仍验证 toast 先于模态弹层收到点击
- [x] 既有软阴影/点位/Info 零绘制/生命周期测试零回退；测试红→绿记录（红灯：`pressed` 字段缺失编译红；绿：toast 模块 + 整树锁全过、全量 605 passed）

**状态：** ✅ 完成（2026-12-15；Close 12px affordance + 不透明底上叠 hover/pressed 圆角层 + release 关闭 + Pointer；`tests.rs` 整树锁同步）
**Verification：** `cargo test toast` + `cargo test toast_gets_the_click_before_modal_popover` + `cargo test`
**Dependencies：** T1
**Files：** `src/toast.rs`、`src/tests.rs`
**Scope：** M

---

### T6 设置卡 SubmitInput 与 Link

**Description：** `settings.rs`：`SubmitInput` 新增 `submit_pressed`，pressed 色 `accent.lerp(text_primary, 0.18)`；左键 press 锚点 → release-inside 调用 `submit`（Enter 立即提交不变）；拖出/离窗复位；`cursor_icon()` hover/pressed Pointer。`Link` 新增 `pressed`，pressed 底 `hover_bg(surface_variant).lerp(text_primary, 0.18)`、文字/下划线保持 accent；左键 press 锚点 → release-inside 发动作消息；拖出/离窗复位；`cursor_icon()` Pointer；`VersionRow` 转发事件时状态保持。TDD 先红后绿。

**Acceptance：**
- [x] `SubmitInput` pressed 色断言（≠idle/hover）；press-only 不提交、release-inside 产出提交 Msg、拖出取消；Enter 立即提交保持；Pointer
- [x] `Link` pressed 底断言（≠hover 底）；press-only 不发 `OpenUrl`/`PerformUpdateAction`、release-inside 发；拖出取消；Pointer；常显下划线保持
- [x] 既有 settings 布局/主题绑定/版本行测试零回退
- [x] 测试红→绿记录（红灯：`submit_pressed`/`submit_pressed_color`/`Link.pressed`/`pressed_bg` 缺失编译红；绿：settings 52 测全过、全量 607 passed）

**状态：** ✅ 完成（2026-12-15；SubmitInput pressed 色 + release 提交 + Pointer；Link pressed 底 + release 触发 + Pointer；4 条既有 press-only 测试同步）
**Verification：** `cargo test settings` + `cargo test`
**Dependencies：** T1
**Files：** `src/settings.rs`
**Scope：** M

---

## Checkpoint C

- [x] T5/T6 红→绿；三件套全绿；`cargo run` 可编译（人工走查 W1–W3 交用户）

---

### T7 review + code-simplify + 回填

**Description：** 三件套；按 `/agent-skills:code-review-and-quality` 五轴评审并做变异验证（建议：导出图标不随 running 切换 / 底栏 press 即触发 / 展开 chevron 两态互换 / 分析重跑错图标 / toast 叠层不画或关闭图标缺失 / 直方图/RowList pressed 视觉缺失，均应抓红并还原）；code-simplify 收口；回填 spec `Status: implemented` + 判据/交付记录、todo 全勾；确认 lock 钉 git rev、无 patch 残留。

**Acceptance：**
- [x] `cargo fmt --check` + `cargo clippy --all-targets -- -D warnings` + `cargo test` 全绿，通过数记录（607 passed / 3 ignored；基线 590 → +17 新测）
- [x] 变异验证记录（7 组全捕获并还原：A 导出图标不切 Stop / B 底栏抬起在区外仍触发 / C chevron 两态互换 / D 分析重跑图标错 / E toast 叠层不画 / F RowList pressed 缺失 / G 直方图按下不记锚点）
- [x] code-simplify 记录（`ui_kit::paint_icon` 去 Theme 参数；Bar 隐藏态清字段态；RowList 拖出清 pressed；过期注释清扫）
- [x] spec `Status: implemented` + 判据回填（danqing 提交）；todo 全勾（W1–W3 人工走查除外）
- [x] `Cargo.lock` git 来源新 rev（`bb24885f`）；无 `.cargo/config.toml` patch；工作树只含本模块改动

**状态：** ✅ 完成（2026-12-15；review 7 组变异全捕获 + simplify + spec/todo 回填；W1–W3 人工走查待用户）
**Verification：** 三件套 + `git status`
**Dependencies：** T1–T6
**Files：** `../danqing/docs/specs/SPEC-loglens-adoption-2026-12-15.md`、`tasks/todo-loglens-adoption.md`、`tasks/plan-loglens-adoption.md`
**Scope：** S

---

## Checkpoint D：完成

- [x] spec 成功判据 1–8 逐条有归属且勾选（第 8 条人工走查 W1–W3 待用户）
- [x] 全 LogLens 可点入口过交互反馈硬规则（框架组件不重复改造）
- [x] 三件套绿 + review / code-simplify 收口

## 人工走查（用户执行，可在 T7 后）

- [ ] W1 底栏：四入口图标+hover 底+pressed+松开触发+手型；窄窗位置计数让位正常
- [ ] W2 表格区：展开 chevron 两态/hover/pressed/手型；列… / 字段… 图标与三态反馈；列宽手柄 EwResize
- [ ] W3 侧栏/弹层/toast：分析面板换字段/重跑与选择器 pressed；RowList pressed+手型；直方图桶行/清除行；Warn toast 关闭图标与 hover/pressed；设置卡提交钮/链接三态
