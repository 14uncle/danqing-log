# Spec: UI 跟进·empty-state（模块 spec）— V1

- @author 十四叔
- @date 2026/12/14
- 状态：proposed（待用户批准）
- 上游：`docs/specs/capability-map.md`（UI 丰富化跟进 V1，已批准）模块 `empty-state`
- 性质：**纯呈现模块**——空的地方从「一片空白/手写两行字」换成框架 `EmptyState`（图标+标题+说明+可选动作钮）；零数据/门控/文案语义改动，动作钮只镜像既有动作

## Objective

复钉后框架新增 `EmptyState` 组件（图标 + 标题 + 说明 + 可选动作按钮，双轴居中，全 Theme token）。把 LogLens 五个空态落点从空白/自绘提示换成它，让「空」看起来是有意设计而非缺内容。

## 已核实事实（侦察所得）

1. **框架组件**（`widget/view/empty_state.rs`，2026-12-08）：`EmptyState::themed(theme, title)` / `.icon(IconKind)` / `.description(text)` / `.action(Button)`（真按钮，hover/disabled/loading 反馈随 Button 契约，组件不重造按钮）/ `.action_elevated()`（动作钮 `shadow_sm` 投影）/ `.bind_theme(...)`（颜色每帧随主题）。标题色 `text_primary`、说明/图标 `text_secondary`。
   **限制**：`title`/`description` 是**构造期静态串**（无 `bind_title`）——落点文案必须静态可定；动态串（打开进度）不适用（见 N1 注）。
2. **落点现状盘点**：

| # | 落点 | 现状 | 换成 |
|---|---|---|---|
| N1 | 无参启动空态（`view.rs:1936`） | **自绘两行字**（「丹青日志 LogLens」16px + 「按 Ctrl+O 打开日志文件」14px，手工测宽居中） | `EmptyState`：`File` 图标 + 标题 + 说明；**loading 变体（文件名+进度行）不动**——它是打开管道的阶段感知加载态本体（interaction-states B3 既定），动态串也不合静态文案限制 |
| N2 | 过滤/搜索 0 命中 | **纯空白**（列表区无任何提示，只有状态栏计数） | `EmptyState`：`Filter` 图标 +「无匹配结果」+ 说明；可选动作「清除筛选」（镜像既有清筛动作，见 Q1） |
| N3 | 会话卡空列表 | RowList 零行 = 空白行区（`sessions_card` 无空态提示） | `EmptyState` 小号：「暂无会话」+ 说明 |
| N4 | 字段分析结果空（空值字段/枚举全跳过） | 空结果区零提示；**选择器初态（字段行列表）非空不属空态** | `EmptyState`：「无数据可分析」 |
| N5 | 合并源卡未加源 | `settings.rs` 行集 `return Vec::new()` = 空白行区 | `EmptyState`：「尚未添加源」+ 指向「加源…」按钮的说明 |
| — | 导出格式/显示列/字段查询弹层 | 永不空（固定行/列行恒在） | **不接**（不硬凑） |
| — | 书签 | 无列表 UI（跳转导航） | **不接** |

3. **宿主形态**（组件是 widget，各落点宿主不同）：
   - **N1/N2 = `LogView` 自绘件内组合**（view.rs）：EmptyState 作字段，sync 转发 `bind_theme`、layout 缓存、paint/事件按态转发（N2 动作钮要吃事件）。
   - **N4 = `analysis_panel` 自绘件内组合**（同法）。
   - **N3/N5 = settings.rs widget 树**：框架**无**通用可见性绑定（`Scrollable::bind_visible` 是滚动语义，不同物）→ 需一个产品侧「条件显形」薄壳（`SoftShadow` 同款 8 方法委托先例在手，成本一次、两处受益）。
4. **图标一律 `IconKind`**（跨模块契约）：候选 `File`（N1）/ `Filter`（N2）/ `List` 或 `Save`（N3）/ `Info`（N5）；N4 无贴切候选（`Info` 已占）——**宁缺不硬凑**，plan 复核后定，找不到合适就纯文字式空态（无图标也成立，`icon` 本就 Option）。
5. **动作钮只镜像既有动作**（地图契约精神）：N2「清除筛选」走既有清筛消息（histogram「清除筛选」同路）；N1 若要「打开文件…」走 Ctrl+O 同一打开消息。**不新开任何能力**（见 Q1）。

## 采纳清单

| # | 落点 | 内容 | 图标 | 动作 |
|---|---|---|---|---|
| A1 | N1 启动空态 | 标题「丹青日志 LogLens」+ 说明「按 Ctrl+O 打开日志文件」 | `File` | Q1 裁 |
| A2 | N2 无匹配结果 | 标题「无匹配结果」+ 说明「试试放宽过滤条件，或清除筛选」 | `Filter` | Q1 裁（镜像清筛） |
| A3 | N3 会话卡空列表 | 「暂无会话」+ 说明「调好过滤/搜索/摆列后可命名保存」 | 待 plan | 不做 |
| A4 | N4 分析结果空 | 「无数据可分析」+ 说明「该字段无可统计的值」 | 待 plan（宁缺） | 不做 |
| A5 | N5 合并源空 | 「尚未添加源」+ 说明「点「加源…」把日志文件加进合并」 | 待 plan | 不做（说明即指路） |

**不做（附理由）**：loading 变体换组件（动态串 + 既定加载态本体）；弹层固定内容的伪空态（永不空）；EmptyStyle 自绘翻版（有组件就用组件）；动作钮新开能力。

## Testing Strategy

- **新锁（≥4）**：
  1. `welcome_empty_state_replaces_hand_drawn_lines` —— 无参启动态列表区画出 EmptyState 字形（标题+说明）且旧自绘两行退役（A/B：换回自绘精确红——断言字形尺寸/位置口径变了）；
  2. `no_match_empty_state_shows_only_when_result_empty` —— 过滤 0 命中出「无匹配结果」、有命中不出（条件显形锁，摘判据精确红）；
  3. `popover_empty_states_show_on_empty_lists` —— 会话卡零会话 / 合并源未加源 两处空态字形在、有行时不在；
  4. `empty_state_action_emits_existing_msg`（若 Q1 裁做）—— 动作钮产出既有消息、无新 Msg 臂。
- **布局守卫复跑**：EmptyState 居中排布不改命中几何（N2 动作钮除外，其命中走组件自身）；既有守卫照绿。
- 基线 **572 绿**（2026-12-14 实测）；双主题人工验收（N 组）。

## Success Criteria

1. A1–A5 落地（Q 裁减项除外）；旧自绘欢迎两行退役、旧注释清掉（清旧文字）。
2. 图标只用 `IconKind`；动作钮只镜像既有动作、无新 Msg 能力（除非 Q1 明裁）。
3. 新锁 ≥4，全量 ≥572 绿、clippy 0、 fmt 过。
4. 人工验收（双主题）：五空态各有图标/标题/说明、居中不越界、动作钮 hover 反馈不丢（硬规则）、loading 变体照旧。
5. 并行会话隔离：本模块需动 `view.rs`（N1/N2 宿主）/`settings.rs`/`analysis_panel.rs`——**按路径 add + 提交前无 patch worktree `--locked` 复验**（共写文件纪律）；`main.rs` 尽量不碰（Msg 若需新增在 plan 核实后 Ask first）。

## Boundaries

- **Always**：用组件不自绘翻版；空态文案静态可定才接（组件限制）；清旧文字；机器锁 + 双主题实机。
- **Ask first**：新增 Msg 变体（动作钮镜像不到既有消息时）；动框架（给 EmptyState 加 bind_title 等）；`main.rs` 改动。
- **Never**：loading 变体换 EmptyState；动作钮新开能力（新文件类型/新过滤语义等）；为永不空的界面造空态。

## Out of Scope（Deferred）

- `context-menus`（框架 context-menu 自带空态风格条目禁用，归该模块）；`theme-segmented`；版本号/发布链。

## 实现记（2026-12-15，与 spec 的分叉）

1. **N2 判据收窄为过滤**（spec 表写「过滤/搜索 0 命中」）：LogLens 的搜索只做命中高亮/导航、**不过滤行集**——0 行只可能来自过滤。判据 = `filtered.is_some() && display_count() == 0`，措辞按真语义勘误。
2. **薄壳 = `SwapWhen` 二显一**（spec Q2 说「条件显形薄壳」）：实现时发现 `layout::distribute` 的 gap 按子件数**无条件计**——单件显隐壳留 16px 幽灵缝；二显一（行集 XOR 空态同一列位）从结构上免掉。隐藏侧不进 `children()`（防焦点遍历/命中）。
3. **`Msg::PickLogFile` 镜像臂**（main.rs ~8 行）：Q1 批准动作钮「Ctrl+O 同路」的必要接线——文件对话框在 `app_key_filter` 键路里，按钮走 `PickMergeSource` 既有对话框模式（请求 Msg → 臂内对话框 → 既有 `OpenFile(PathBuf)` 出口）。测试锁只到 Msg 为止，不触真实桌面（家法）。
4. **N3 图标 `Save`**（原 `List` 画出来是台账打勾形，2026-12-15 用户裁换）/ **N5 图标 `Plus`**；N4 无图标（Q3）。动作钮图标 `Folder`/`Close`。
5. **loading 变体留自绘两行**：动态串（文件名+进度）不合 EmptyState 静态文案限制，且是打开管道阶段感知加载态本体（interaction-states B3 既定）。
6. **锁前必先 `layout`**：EmptyState 几何缓存在自身 layout（框架每帧 sync→layout→paint），直调 paint 的测试要补这步——首批三锁同病红过一轮，锁注释已记。
7. **实机缺陷两条同根（2026-12-15 N 组试跑，复现锁先行双红后修）**：`EmptyState::layout` 是**填充语义**（返回约束上限，见 plan 核实①勘误）——
   ① **N3/N5**：`SwapWhen` 原样交给 Column → 整列撑成约束高，名字框/删除钮、加源行/时间参数/退出合并全被推出卡外 → 修 = SwapWhen b 侧定高槽位 `EMPTY_SLOT_H`（内容自然高 ~108 + 呼吸）；
   ② **N4**：`result_logical_rows` 枚举臂空态算 0 内容行（账画不同源）→ 内容区≈0，「无数据可分析」贴窗口底缘、说明被裁 → 修 = 空态块自占 5 行账目（数值臂空态虚占 7 行的账画不同源同修）。
   防复发锁：`empty_state_slot_does_not_inflate_card` / `empty_result_reserves_room_for_empty_state`（修复前精确红：卡高 900 / 实得 4 行）。

## 人工验收（2026-12-15 用户实机，双主题）—— ✅ 全过

清单原文 = `tasks/acceptance-pending.md` N 组（N1 启动空态 / N2 无匹配结果 / N3 会话卡空 / N4 分析结果空 / N5 合并源空 / N6 回归眼）。**首跑撞出缺陷 2 条**（实现记⑦：EmptyState 填充语义同根——N3/N5 撑满列、N4 贴底），复现锁先行修复后 **N3/N4/N5 复验通过**，零遗留。N3 图标同轮用户裁换 `List`→`Save`（实现记④）。

## Open Questions

| # | 问题 | 建议 |
|---|---|---|
| Q1 | N1/N2 要不要动作钮（「打开文件…」/「清除筛选」）？ | **做**：均镜像既有动作（Ctrl+O 同路 / 清筛同路），按钮自带硬规则反馈，纯提示牌换按钮是可发现性净赚；若裁不做则 N1/N2 为只读空态 |
| Q2 | N3/N5 需要产品侧条件显形薄壳（框架无通用 bind_visible）——立薄壳还是这两点降级纯文字提示？ | **立薄壳**：`SoftShadow` 同款 8 方法委托手法已在手，一次成本 N3/N5 两处受益，且后续模块（context-menus 条目态）可能复用 |
| Q3 | N4 图标无贴切候选（宁缺不硬凑）——无图标空态可接受？ | **可接受**：`icon` 本就 Option，标题+说明已成体；硬凑一个错义图标比没有更糟 |
