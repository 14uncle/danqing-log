# Todo: UI 跟进·empty-state

- @author 十四叔
- @date 2026/12/14
- spec：`docs/specs/SPEC-ui-empty-state.md` ｜ plan：`tasks/plan-ui-empty-state.md`

## 任务

- [x] T1 `SwapWhen` 条件显形薄壳（**二显一**——Column gap 无条件计（`layout::distribute`），单件隐位留幽灵缝，二显一从结构上免掉）+ N3 会话卡「暂无会话」（`Save` 图标——原 `List` 台账打勾形，用户裁换）+ N5 合并源「尚未添加源」（`Plus` 图标）
- [x] T2 view.rs：N1 欢迎空态 + 动作钮「打开文件…」（`Msg::PickLogFile` 镜像臂，`PickMergeSource` 对话框模式）+ N2 无匹配结果 + 动作钮「清除筛选」（`Msg::ClearFilter`）+ 旧自绘欢迎两行退役清注释（loading 变体留自绘——动态串+加载态本体）
- [x] T3 analysis_panel：N4 结果空「无数据可分析」（无图标，Q3）；作用域行保留
- [x] T4 新锁 4 条 + A/B 双批精确红 + 全量验证 **576 绿**（572+4）/ clippy 0 / fmt 过
- [x] T5 记账（验收 N 组入总清单 + 本文件；spec 实现记已落，人工验收节待实机后回填）

## 新锁与 A/B 记录

| 锁 | 抓什么 | A/B |
|---|---|---|
| `welcome_empty_state_replaces_hand_drawn_lines` | 欢迎空态动作钮 accent 底（EmptyState 独有签名，旧自绘零矩形）+ 字形真画 | 摘 `.action(...)` **精确红** |
| `no_match_empty_state_only_when_result_empty` | 0 命中出/有命中不出/无过滤不出（三态对照） | 摘判据 `else if false` **精确红** |
| `popover_empty_states_show_on_empty_lists` | SwapWhen 谓词互补（零会话/有会话/未加源）+ 空态真画一遍 | 翻谓词 **精确红**（「零会话应显空态侧」） |
| `empty_state_actions_emit_existing_msgs` | N1 钮→`Msg::PickLogFile`（压+抬两投，Button 契约）；N2 钮→`Msg::ClearFilter` | 摘动作/换 Msg 双向 **精确红**（上下半各咬各的） |
| `empty_state_slot_does_not_inflate_card`（缺陷复归锁） | 空态侧定高槽位，卡高不撑满（N3/N5 实机缺陷） | 摘槽位钳制 **精确红**（卡高 900） |
| `empty_result_reserves_room_for_empty_state`（缺陷复归锁） | 空态块自占行账目 + 字形不出面板（N4 实机缺陷） | 摘账目留行 **精确红**（实得 4 行） |

## 人工验收（✅ 2026-12-15 用户实机全过，双主题）—— 清单以 `tasks/acceptance-pending.md` N 组 N1–N6 为准

> 首跑撞出缺陷 2 条（填充语义同根）修复后复验通过；N3 图标用户裁换 `Save`。

- [x] N1 无参启动：图标+标题+说明居中、「打开文件…」钮可点开对话框；打开中 loading 行照旧
- [x] N2 过滤/搜索 0 命中：「无匹配结果」+「清除筛选」钮回全量；有命中不出
- [x] N3 会话卡零会话：「暂无会话」+ 命名框/删除钮照旧在卡内；存一个会话后换回行集
- [x] N4 分析空值字段：「无数据可分析」完整落在面板内；正常字段照旧出结果
- [x] N5 合并源未加源：「尚未添加源」指路 + 加源行/时间参数/退出合并照旧在卡内；加源后换回行集
- [x] N6 回归眼：hover/焦点反馈不丢（硬规则）、弹层/表头/状态栏照旧

## 阶段记账

- 实测测试数：**578 绿**（186 lib + 378 main + 11 genlog + 3 keygen；基线 572 + 4 新锁 + 缺陷复归锁 2）。clippy 0 / fmt 过。改动面 = `view.rs` + `settings.rs` + `analysis_panel.rs` + `main.rs`（仅 `Msg::PickLogFile` 定义 + 对话框臂 ~8 行，Q1 批准的必要接线）+ 文档族。
- **N 组首跑缺陷 2 条已修（2026-12-15，复现锁先行双红 → 修 → 转绿）**：同根 = `EmptyState::layout` **填充语义**（plan 核实①误读已勘误）。① N3/N5 空态撑满列、兄弟件被推出卡外 → `SwapWhen` b 侧定高槽位 `EMPTY_SLOT_H=140`；② N4 账画不同源、空态贴窗口底缘 → `result_logical_rows` 空态块自占 5 行。防复发锁 `empty_state_slot_does_not_inflate_card` / `empty_result_reserves_room_for_empty_state`（修复前精确红：卡高 900 / 实得 4 行）。**N3/N4/N5 待用户复验**。
- review：**APPROVE，零 Critical / 零 Required**（五轴，2026-12-15）。FYI×2 记档：spec N2 措辞「过滤/搜索 0 命中」按真语义收窄为**过滤**（LogLens 搜索只高亮不过滤行集，实现记已勘误）；锁前必先 `layout`（EmptyState 几何缓存在自身 layout，直调 paint 的测试要补这步——框架每帧 sync→layout→paint 本就如此，锁注释已记）。
- code-simplify：色比对公式三份同形（`want` 数组 ×3）收 `find_color_rect` 单点 + `paints_color_at` 薄包装；事件转发收 `active_empty` 一次性取用（clippy `collapsible_if` 顺手收）。判收口。
- 提交：**本次执行（用户 go）**。按路径 8 件（`view.rs`/`settings.rs`/`analysis_panel.rs`/`main.rs` + SPEC/plan/todo + acceptance）。`Cargo.lock` 零改动。**共写文件纪律**：view.rs/main.rs 按路径 add；push 前无 patch worktree `--locked` 复验（[[parallel-sessions-dirty-tree]]）。
