# SPEC-live-tail-follow: 实时追新自动钉底 (默认跟随 + stick-to-bottom)

> 作者: 十四叔 · 日期: 2026-12-13 · 状态: **待批**
> 流水线: spec → plan → build → review → code-simplify (spec 写完不立即编码)
> 所属: `capability-map-live-tail-feedback.md` 模块 **live-tail-follow** (1/3)
> 来源: 小众软件论坛 Jackxwb 回帖 (2026-12-13) 原话:「实时看日志有点不太方便，不会自己
> 滚动到最新的日志上」+「以前有一款能秒开大文件，实时日志文件也能自动滚动的」
> 维护口径: 缺陷可接 —— 按「同类工具基本行为缺失 = 缺陷」接, 不排新功能队
> 交互反馈硬规则 (农场 2026-12-07): follow 态必须有可见反馈 —— 状态栏随动 (判据 §5-7)

## 0. 背景 (为什么做 / 为什么现在)

follow 机制**早已存在**, 但开箱即废:

- 默认关 (`main.rs:662` `follow: false`), 换文件复位 (`app_open.rs:321`);
- 开启只有两条路: `f` 键 (`toggle_follow`, `main.rs:1009`) 与 End 键 (GotoEnd,
  `main.rs:1344`) —— **滚轮/滚动条滚到底部不会重钉** (ScrollRows/ScrollTo 只脱钉不重钉,
  `main.rs:1312`/`1324`); 而状态栏「· FOLLOW」只在开启后出现 → 发现性 = 0;
- 打开文件固定落顶 (`app_open.rs:299` `set_top(0.0)`) —— 实时场景打开先看到第 1 行。

于是「不知道 `f` 的用户, live-tail 永远不跟手」——正是陌生用户反馈的原句。自动滚动是
同类工具的基本预期 (用户原话佐证), 按缺陷修。

## 1. Objective

**用户故事**: 我开着一个正在被写入的日志实时看 —— 新行来了视口自动跟到最新; 我要回头
翻旧日志, 往上滚它就停下等我; 翻完回到最新, 它又继续跟; 我跳去搜索命中/书签看中间,
它绝不把我拽回底部。全程不需要知道任何快捷键。

**成功的样子**: 打开持续追加的日志, 零操作视口钉在最新行; 手动滚动/导航与自动钉底互不
打架; 状态栏「· FOLLOW」如实反映; 合并时间线同语义 (D4 通过时)。

## 2. 现状 (修前基线; 行号 = 2026-12-13 dev 树)

| 行为 | 现状 | 位置 |
|---|---|---|
| follow 默认 | false (启动 / 换文件复位) | `main.rs:662` / `app_open.rs:321` |
| 开启路径 | `f` toggle / End | `main.rs:1009` / `main.rs:1344` |
| 关闭路径 | 上滚轮 / 滚动条上拖 / `f` | `main.rs:1312` / `main.rs:1324` |
| 追加行为 | follow → 钉底+选末行; 否则视口不动 | `app_open.rs:372` |
| 打开落点 | 落顶 | `app_open.rs:299` |
| 导航跳转 | 搜索/书签/跳行**不触碰 follow** —— 跟进中跳中部, 下次追加即被拽回 (f 态既有行为, 默认跟开启后会放大成通病) | — |
| 状态反馈 | 单文件「· FOLLOW」/ 合并「· 跟随」 | `app_status.rs:158` / `:90` |
| 合并时间线 | 独立 `m.follow`; 合流钉尾覆盖锚定已有; **滚动脱钉疑似缺失** (grep 全文件无 `follow = false`) | `merge_view.rs:392/688/703/797` |

## 3. D 裁决

### D1 打开落点与默认跟随 = 落底 + 默认钉底 (tail 语义) 【推荐 A, 待裁】

- fresh 打开落**底部** (`set_top(max_top())`, 选末行), `follow = true`。
- 理由: 日志排障的默认诉求是「最新发生了什么」; 实时场景开箱即跟 (用户记忆点
  「自动滚动」); 从头读一键可达 (GotoStart 通路已在)。
  落顶+默认跟 = 不成立组合 (追加即把读首行的人拽走); 落底+不跟 = 追加挤走视线。均排除。
- **备选 B (最小变更)**: 落顶不变, 仅补 D2 重钉 —— 修「追不上」, 不修「打开看不到最新」,
  实时用户开文件后需按一次 End。
- 影响面: fresh 打开相关测试落点改判 (逐条注明); 追加 (`apply_appended`) 落点语义
  **不动**; 轮转重建 (`apply_rebuild`) 落点**现状 = 重置落顶** (`app_open.rs:239`,
  2026-12-13 plan 阶段核实勘误: 原写「保位」不实 —— 「旧快照保持可见可滚」指在途期间),
  本模块只加「重建前在跟 → 重建后钉底」适配 (D2), 非跟随态的落顶现状不动。

### D2 统一钉底状态机 (落点驱动, 判定收口单点) 【本模块核心】

「follow = 用户正在看尾部」, 由**落点**唯一决定, 弃用散落判定:

- **重钉 (→ true)**: 任何落到底部的滚动/导航 —— 滚轮滚到底 / 滚动条拖到底 (现状只
  「保持」不「重钉」, 改) / End (已在) / 搜索、书签跳转落在底部命中 / 回底拖拽。
- **脱钉 (→ false)**: 任何落点离开底部的滚动/导航 —— 上滚 / 上拖 (已在) / GotoStart /
  搜索、书签跳中部命中 —— **新增: 导航类** (现状不触碰 follow; D1-A 开启后不补这条,
  看命中的人会被追加拽回, 必须补)。
- **追加**: follow → 钉底+选末行 (现状 `app_open.rs:372` 语义不变)。
- **轮转重建适配** (2026-12-13 plan 阶段补): 重建落地时**重建前在跟 → 钉底且保持跟随**
  (live-tail 遇 logrotate 不断跟); 非跟随态维持现状落顶。否则「自动滚动」轮转即断,
  模块目标不成立。
- **「在底部」判据** (OQ3 已答, 2026-12-13): `hint || top >= max_top()` —— `hint` =
  滚动条拖拽自带的几何 `at_bottom` 旗 (拇指触底, 补「条底 ≠ count−1」的两界缝隙,
  `main.rs:432` 注释之由); 其余路径纯数值。~~**滚动几何两界模型不动**~~ ——
  **已回折 (2026-12-14)**: bottom-clamp delta 将两界合并 (`max_top = count −
  可见行`, 毫行定点探针), hint 降为毫行浮点防御; 见 `SPEC-bottom-clamp.md` 与
  其 §10 实现记。plan 收口成**单点判定函数**, 所有移动落点的
  Msg 收尾调用 —— 家族病史教训: 同一判定多处手抄必漂。
- ~~**不触碰**: 点行选中 / 展开折叠~~ **D2 修订① (2026-12-14 双路 review 并账):
  改判为脱钉** (读意图 —— 看具体行即停跟); 过滤重建/会话恢复等意图回顶类按
  修订② **无条件脱钉** (想继续追过滤结果: 滚到底即重钉, 人工验收 7)。

### D2 修订 (2026-12-14 双路 review 并账) 【6 必修的裁决落点】

1. **点行选中 / 展开折叠 → 脱钉** (原「不触碰」名单剔除): 读意图 =「看具体行」
   → 停跟。不改的话默认跟随下点行后 250ms 内的追加会把选中拽到末行 (Ctrl+C
   错行); 展开读子行同族。
2. **落点两类模型**: **位置类** (滚动/End/回底) 走谓词 `at_bottom_now(hint)`;
   **意图类** (点行/展开/Home/搜索·书签·追踪跳转/过滤交卷/回全量/清过滤/会话
   回顶) **无条件脱钉** —— 修 ≤1 行显示集上谓词恒真把手动脱钉重新点燃的退化
   (「落点唯一决定」只对位置类成立: 意图类的目标是「去看某处」, 不是「看尾部」)。
3. **单文件生命周期落点直写 single 字段** (`land_filter_result` / 回全量 /
   清过滤 / 会话回顶 / `apply_rebuild` / `apply_appended` 落点): 不经工作区
   路由 —— 这些事件语义上属于单文件; 合并期 (job 在途窗口) 合并视口/跟随
   **零触碰**。**路由只属于用户导航**。合并侧直写点 (追踪/跳书签) 补脱钉 ——
   审计表按 `set_top` 盘点会漏掉这些直写点。

### D3 `f` 与 End 语义不变 【不动】

- `f` = 手动钉底开关 (开 = 跳底+钉, 关 = 脱钉); End = 跳底+重钉; 合并态 `f` 只动
  `m.follow` (既有 D4 裁决与锁保持)。
- `f` 关在底部后, 下一次「回底」滚动/导航仍按 D2 重钉 —— 手动关闭是一时的,
  「又到尾部看」即恢复跟随 (与终端类工具同习语)。

### D4 合并时间线同批同语义 【推荐, 待裁】

- 合流钉尾已有 (`append_source` follow 覆盖锚定, `merge_view.rs:703`); 补齐三件:
  ① 进合并/追平完成默认钉尾 + `m.follow = true`; ② 脱钉/重钉按 D2 同一状态机的
  合并落点版; ③ 两个已核实缺口 (2026-12-13 plan 阶段, 原「疑似」转实锤):
  **合并滚动从不脱钉** —— ScrollRows/ScrollTo 处理器读写的全是单文件 `self.follow`
  (`main.rs:1312`/`1324`), 合并态滚动毫无反应 (`merge_view.rs` 全文无 `follow = false`);
  **End 错开单文件 flag** —— GotoEnd 写 `self.follow = true` (`main.rs:1348`) 不路由,
  合并态按 End 会把单文件跟随误开。修法 = follow 读写同 `cur_top`/`set_top` 一样
  加工作区路由访问器 (`main.rs:935` 先例), 两缺口一次消解。
- 【备选】合并挂后, 本模块只做单文件 —— 缺点: 同一缺陷修两遍, 合并用户再报同病。

### D5 不做 (明确排除)

平滑滚动动画 / 追新心跳 (属 `live-tail-liveness`) / follow 态持久化进会话 / 提示音。

## 4. 范围

- 改动面: `main.rs` (Msg 滚动/导航处理 + `toggle_follow` + 构造器) / `app_open.rs`
  (`apply_fresh` 落点与默认) / `merge_view.rs` (D4) / `tests.rs` (锁)。
  **预期零框架/引擎改动**。
- 同批不碰: `window-resize` / `live-tail-liveness` (地图另模块)。

## 5. Success Criteria (机器判据)

1. fresh 打开后 `follow = true` 且 `top = max_top` (D1-A 时; 备选 B 则只验重钉组)。
2. 追加到达时 follow 态视口钉在最新行 (现行为锁保持)。
3. 上滚/上拖脱钉 (现锁保持, 含 `touching_the_scroll_bar_at_the_bottom_keeps_follow`
   的「拖到条底不算往回」语义)。
4. **新**: 滚轮/滚动条回到底部自动重钉 (A/B 红: 摘重钉判定 → 精确红)。
5. **新**: 搜索跳中部 / GotoStart 脱钉, 追加不拽回 (A/B 红: 摘导航脱钉 → 精确红)。
6. **新**: 轮转重建时在跟 → 重建后钉底且保持跟随 (A/B 红: 摘 rebuild 适配 → 精确红);
   合并态滚动脱钉 / End 不串单文件 flag (D4 缺口修复锁)。
7. `f` / End / 合并 `f` 既有语义锁零破坏 (`follow_key_in_merge_toggles_merge_follow_only`
   / `merge_follow_pins_timeline_tail` 等)。
8. 状态栏「· FOLLOW」「· 跟随」与真实态同步 (交互反馈硬规则; 新增状态变化路径不漏
   `refresh_status`)。
9. 三件套绿 (fmt / clippy `-D warnings` / 测试全绿); 测试基线 521 起算只增不减
   (打开落点改判类逐条注明)。

## 6. 人工验收 (实机, 交付前用户走)

1. 脚本持续追加日志, 打开它零操作 —— 视口钉最新, 状态栏 FOLLOW 在。
2. 上滚翻 100 行读 —— 不被拽走; 回到底部 —— 自动恢复跟随。
3. 搜索跳中部命中 + 文件继续追加 —— 停在命中处不被拽。
4. `f` 关/开、End 跳底 —— 与现状一致。
5. 合并活日志多源 (若 D4 通过) —— 新事件钉尾, 上滚脱钉, 回底重钉。
6. 双主题下状态栏 FOLLOW 字样可辨。
7. 过滤后滚到底部 —— 恢复过滤结果的实时追新 (D2 规则一致语义)。
8. 活日志轮转 (截断/重建) —— 在跟则继续钉底, 不断跟 (D2 rebuild 适配)。
9. 短文件 (< 一屏) 打开落底观感 —— T0 探针已记录形态; 若判不可接受, 按 plan 触发器
   另立「贴底钳制」小 spec (动滚动几何, 不混进本批)。
   **触发器 2026-12-14 已兑现** (用户实机判不可接受: 滚动条拉到底最新行占首行位)
   → delta spec `SPEC-bottom-clamp.md` (待批); 本 spec 其余验收判据不变。

## 7. Testing Strategy

- 表驱动 + A/B 精确红铁律 (先摘实现验红再转绿); 锁进 `tests.rs` (main 行为) 与 merge
  既有测试区; `view.rs` 预期零改动 (不动滚动几何)。
- 每条 D 裁决 ≥1 条行为锁; 状态机判定函数单测 (在底/离底/容差边界)。

## 8. Boundaries

- **Always**: 中文注释/doc; 测试先行 + A/B 红; 三件套全绿才交; 锁名说人话。
- **Ask first**: 改 `f`/End 语义 (D3 说不动)、动 `apply_rebuild` 落点、动会话持久化、
  任何框架/引擎改动 (本模块预期零)、commit/push。
- **Never**: 不动 `state.json`/`columns.json` 数据格式; 不 shell 写文件; 不为过测试弱化既有锁。

## 9. Out of Scope (Deferred)

- 平滑滚动动画 (瞬跳即现状, 无用户诉求)。
- follow 态持久化进会话 (观看态不落盘)。
- 追新心跳/卡死 —— `live-tail-liveness` 模块。
- 窗口拖拉 —— `window-resize` 模块。

## 10. Open Questions (待裁; 括号内为推荐)

1. **D1 落点**: A 落底+默认钉底 (推荐) vs B 保持落顶仅补重钉? —— **已答 2026-12-13
   "go": 取 A**。
2. **D4 合并**: 同批 (推荐) vs 挂后? —— **已答 2026-12-13 "go": 同批**。
3. 「在底部」判定容差 —— **已答 (D2 判据)**: `hint || top >= max_top()`, 滚动几何
   两界模型不动。

## 11. 实现记 (build 阶段回填)

- **T0 探针结论 (2026-12-13)**: 短文件落底形态实锤 =「末行独占第一行槽 + 下方留白」
  (10 行文件 `top=9` 真画一遍, 槽位集 {0}; 对照 `top=0` 槽位集 {0..9})。既有滚动
  模型形态 (End/f 今日同款), **非本批引入**。记录锁
  `short_file_lands_with_tail_row_at_top_slot_recording_lock` (view.rs 画测区)。
  按 plan R1 触发器: 不做贴底钳制, 短文件观感留人工验收 9 判——不可接受时另立
  「贴底钳制」小 spec。
- **T1 (2026-12-13)**: follow 路由访问器 (`cur_follow`/`set_follow`) + `pin_bottom`
  落地; 合并两缺口 (滚动从不脱钉 / End 串单文件 flag) 消解; D4① 入口默认钉尾落
  `apply_merge_outcome` (首次进合并钉尾跟随; 重建在跟才钉 —— carry 保位与钉尾
  覆盖锚定两语义分叉)。**改判 5 支**: `merge_switches_workspace_and_preserves_
  single_state` (top/cur_selected 断言 0 → 尾行, D4①) + `follow_key_in_merge_...` /
  `merge_follow_pins_timeline_tail` / `append_source_keeps_selection_on_same_row` /
  `rebuild_reapply_carries_...` 四支加「解除入口默认跟随」归一化行 (各带注明)。
  **计划微调**: 谓词 `at_bottom_now` 挪 T3 与其消费点同批 (T1 只路由, clippy
  死码闸下不加 `#[allow]` 防腐剂)。
- **T2 (2026-12-13)**: D1-A 落地 `apply_fresh` —— 清场**后** `workspace = Single`
  兜正 + `pin_bottom` + `set_follow(true)`; 落点后移避开「display_count 吃旧展开
  图」次序陷阱。既有 apply_fresh 测试**零改判** (都不验落点)。
- **T3 (2026-12-13)**: 单点谓词 `at_bottom_now(hint)` + `sync_follow` (变化才写+刷,
  写态与 refresh 成对收口) 落地; plan §2 审计表 14 点全收口 —— 滚动双点 /
  GotoStart / GotoEnd 改 sync, 过滤族三点 (清过滤/回全量/交卷) 脱钉,
  `jump_to_file_line` 脱钉, `apply_rebuild` 在跟钉底分支, 会话恢复脱钉。
  **交卷缝**: tick 过滤落点抽 `land_filter_result` (注入惯例直喂锁, 零线程)。
  A/B 摘除红 2 轮 (交卷 sync 摘除 → 腿 3 红; 谓词 `||`→`&&` → 矩阵红)。
- **实现分叉记录 (与 spec 措辞的三处实况)**: ① D2「搜索跳到底部命中 → 重钉」在
  「命中置视口中部」惯例下数值不可达 (`top = row−PAGE_ROWS/2` 恒 < `max_top`),
  谓词作防御分支保留, 落底命中场景实际一律脱钉; ② GotoStart/会话/过滤回顶在
  ≤1 行文件上按落点判定会重钉 (`top=0=max_top`) ——「落点唯一决定」的诚实边缘,
  不特判; ③ 1 行文件滚轮上滚不再脱钉 (落点仍在底) —— 旧无条件脱钉被统一语义
  覆盖, 无实际场景损失。
- **状态栏随动核查 (交互反馈硬规则)**: 全部 follow 写点成对刷屏 —— `sync_follow`
  变化才刷 (统一收口) / `toggle_follow` 刷 / `apply_fresh`、`apply_merge_outcome`
  函数尾 `refresh_status` ✓。
- **对账 (2026-12-13)**: 测试 **521 → 533** (新增 12 锁: T0×1 / T1×4 / T2×1 /
  T3×6; 改判 5 支零删锁零弱化); clippy 0 / fmt 过 / `cargo build --locked` 过 /
  **`Cargo.lock` 零变化** (零框架/引擎改动承诺兑现)。零 commit (农场纪律:
  未获指示不 commit/push; 人工验收九条待用户实机)。
- **人工验收 (2026-12-14 用户实机: 九条全过, 「验收通过」)** —— 步骤/素材/工具见
  `docs/acceptance-runbook.md` (§3 A/C/D 组; 喂料工具 `tools/logfeed.py`)。验收 9
  的触发器兑现为 `SPEC-bottom-clamp.md` (已实现并随本批同验)。review 观测两条
  (过滤在途重钉被交卷撤销 / 拖条后 selected 不跟) 按「规则一致」判读接受。
- **review 并账 (2026-12-14, 双路评审均 REQUEST CHANGES → 全修)**: 五轴 REQUIRED
  ×2 (追踪交卷 / 合并跳书签 = **绕过 `set_top` 审计的直写点**漏脱钉 —— plan R3
  预警形态) + 红队 REQUIRED ×4 (合并期过滤/搜索/重建/追加交卷**跨工作区踩踏**;
  点行选中被追加拽走 = Ctrl+C 错行; ≤1 行退化**反钉撤销手动脱钉**;
  `apply_rebuild` 缺合并守卫 + 假先例注) → **D2 修订三条** (见上节) + 修复六族:
  ① 单文件生命周期落点**直写 single 字段** (`land_filter_result` / 回全量 /
  清过滤 / 会话回顶 / `apply_rebuild` / `apply_appended` + tick 搜索交卷守卫);
  ② 意图类脱钉单点 `unfollow_reading_intent` (点行 / 展开折叠 / Home / 跳命中 /
  跳书签 / 追踪), `toggle_expand` 折叠后 top 钳回真底 (红队#5);
  ③ 合并侧直写点补脱钉 (追踪 `m.follow = false`; 跳书签 `was_follow` + refresh
  在 `set_status` **之前** —— 家族①次序); ④ 清旧文字两处 (ScrollTo 枚举注 /
  touching 锁注改指 hint 位) + `apply_fresh` 假先例注改指 `reload_file`。
  **+7 锁** (全部实现前精确红; 两支初稿夹具断言错 —— 展开行数 5≠4 / 追踪落点
  是**过滤视图**位 0 —— 当轮修正, 锁核心断言不变):
  `filter_landing_in_merge_writes_single_view_only` /
  `clicking_a_row_stops_follow_so_append_keeps_the_selection` /
  `single_hit_filter_landing_keeps_manual_unfollow` /
  `rebuild_landing_in_merge_leaves_merge_view_alone` /
  `merge_trace_jump_unfollows` /
  `merge_bookmark_jump_unfollows_and_keeps_rank_suffix` /
  `collapse_clamps_top_and_expand_unfollows`。
  **对账**: 533 → **540** 全绿 (186 lib + 340 main + 11 genlog + 3 keygen);
  clippy 0 / fmt 过。**验证环境注**: 复跑时工作树已被并行 repin 会话改
  `Cargo.lock` (danqing 复钉 `e96d9f7`, 带 windows 0.61.3 双版本共存) —— 非本批
  改动, 540 绿是在该 lock 态下的结果 (本批 src 零框架依赖变化, 兼容)。
  **记录不修**: 红队#6 过滤在途窗口重钉被交卷撤销 (记入人工验收 7 判据观测);
  红队#7 拖条重钉后 selected 不跟 (T17「抓条不动选中」与「选中=读位置」语义
  交界, 待实机裁)。
