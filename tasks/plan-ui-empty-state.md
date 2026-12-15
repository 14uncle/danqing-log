# Plan: UI 跟进·empty-state

- @author 十四叔
- @date 2026/12/14
- spec：`docs/specs/SPEC-ui-empty-state.md`（已批准，Q1 动作钮做 / Q2 立薄壳 / Q3 N4 无图标可）
- 性质：纯呈现；动 `view.rs`（N1/N2 宿主）+ `settings.rs`（N3/N5）+ `analysis_panel.rs`（N4）+ 新薄壳；`main.rs` 仅 1 个镜像 Msg 臂（见核实④，Q1 批准的必要接线）

## 关键设计

1. **`ShowWhen` 条件显形薄壳**（settings.rs 内，`SoftShadow` 同款 8 方法委托）：
   `visible: bool`（sync 从谓词闭包取）；隐藏时 `layout` 归零、`paint`/`event` 跳过、
   `children()` 返回空切片（防隐藏件进焦点遍历/命中）。
2. **N1/N2 = LogView 字段组合**（view.rs）：两个 `EmptyState` 字段（欢迎 / 无匹配），
   sync 转发、layout 缓存、paint 按态画（EmptyState 自身 `content_origin` 双轴居中——
   paint 传整个列表区即自动居中）、event 按态转发（动作钮要吃点击）。
3. **N4 = analysis_panel 同法组合**；**N3/N5 = ShowWhen + EmptyState** 挂 settings 树。
4. **EmptyState 静态文案**（组件限制）——五落点文案全部构造期定，loading 变体不换。

## 任务分解

- **T1** `ShowWhen` 薄壳 + N3（会话卡「暂无会话」）+ N5（合并源「尚未添加源」）。
- **T2** view.rs：N1 欢迎空态（含动作钮「打开文件…」）+ N2 无匹配结果（含动作钮「清除筛选」）+ 旧自绘两行退役清注释。
- **T3** analysis_panel：N4 结果空（无图标，标题+说明）。
- **T4** 新锁 ≥4 + A/B + 全量验证（基线 572）/ clippy 0 / fmt 过。
- **T5** 记账（验收 N 组 + spec 回填节 + 本账）。

## 计划核实（事实，非估计）

1. ~~**`EmptyState::layout` 返回内容自然尺寸**~~ **勘误 (2026-12-15 实机缺陷)**:
   `EmptyState::layout` 是**填充语义** —— `constraints.constrain(constraints.max())`
   (返回约束上限, 内容 paint 期经 `content_origin(area)` 在传入 area 内居中)。
   当时只读了函数中段没读 return, 结论写反。两个后果: SwapWhen 把填充值交给
   Column 撑满整列 (N3/N5 缺陷)、分析面板行账目不给空态留高 (N4 缺陷) —— 均已修
   (定高槽位 `EMPTY_SLOT_H` / 空态块自占 5 行账目), 复归「宿主传目标区、内容
   居中」的正确用法。
2. **镜像消息**：N2「清除筛选」= 既有 `Msg::ClearFilter`（main.rs:564，臂 :1560）零 main.rs 改动。N1「打开文件…」：文件对话框在 `app_key_filter` **键路**里（main.rs:1974，`rfd` → `Msg::OpenFile(p)`），按钮要走 **`PickMergeSource` 同款既有对话框模式**（main.rs:1398 先例：请求 Msg → 对话框在臂内开 → 已选 Msg）→ 需新增 `Msg::OpenFilePicker` 臂 **~6 行**（对话框 → `Msg::OpenFile(p)` 同一出口）。这是 Q1 批准「Ctrl+O 同路」的必要接线；**测试走 `OpenFile(PathBuf)` 直注不触真实桌面**（家法，`MergeSourcePicked` 先例）。
3. **N2 判据**：`has_file && 可见行数 == 0 &&（过滤或搜索生效）`——LogView sync 已有 `filtered`/命中状态可派生（build 时就地核字段名）。
4. **N4 判据**：`AnalysisResult::Numeric(count == 0)` 或 `Enum(top 空 && others == 0)` = 无可统计值；选择器初态（字段行）不属空态不接。图标 Q3 裁宁缺。
5. **RowList 零行几何**（pick_list.rs:212 layout）与会话/合并行集来源（`merge_source_rows` 空集在 settings.rs:1020）build 时就地核；ShowWhen 与行集**同源谓词**（防判据与行集漂移，锁里断言两者互补）。
6. **共写文件纪律**：view.rs/main.rs 改动按路径 add；提交前无 patch worktree `--locked` 复验（[[parallel-sessions-dirty-tree]]）。

## 新锁设计（≥4，均 A/B 精确红）

| 锁 | 断言 | A/B |
|---|---|---|
| `welcome_empty_state_replaces_hand_drawn_lines` | 无参启动态出 EmptyState 字形（16px 标题退役，组件字号口径） | 换回自绘红 |
| `no_match_empty_state_only_when_result_empty` | 0 命中+过滤生效出「无匹配结果」、有命中/无过滤不出 | 摘判据红 |
| `popover_empty_states_show_on_empty_lists` | 会话零行/合并未加源出空态字形，有行时不在 | 摘 ShowWhen 谓词红 |
| `empty_state_actions_emit_existing_msgs` | N1 钮 → `OpenFilePicker` 臂存在且出口 = `Msg::OpenFile` 同路；N2 钮 → `Msg::ClearFilter`（直注不触对话框） | 摘动作红 |

## 风险与边界

- view.rs 巨石文件：只做「字段 + sync/layout/paint/event 各一小段转发」，不重构既有行渲染。
- 隐藏件焦点遍历：ShowWhen 隐藏时 `children()` 空切片（核实过默认遍历走 `children()`）。
- 动作钮反馈随 Button 契约（interaction-states 免费获得）；hover/禁用过 2026-12-07 硬规则。
