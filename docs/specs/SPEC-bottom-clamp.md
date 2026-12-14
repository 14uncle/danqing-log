# SPEC-bottom-clamp: 贴底钳制 (视觉在底部) — delta

> 作者: 十四叔 · 日期: 2026-12-14 · 状态: **已实现 + 已验收** (2026-12-14 用户实机
> 「验收通过」; delta 已回折父 spec `SPEC-live-tail-follow.md` 的 D2 判据节)
> 流水线: spec → plan → build → review → code-simplify (spec 写完不立即编码)
> 类型: **delta spec** —— 对 `SPEC-live-tail-follow.md` 的后续变更 (原 spec 描述现行
> 系统, 本文只写变更面; 上线后回折原 spec 并标 implemented)
> 触发: 原 spec 人工验收 9 的预置触发器**已兑现** —— 2026-12-14 用户实机判不可接受:
> 「滚动条拉到底，最新行始终出现在首行位置，这个符合设计吗？」(live-1k.jsonl 跟随态
> 实测: 最新行占列表区第一行槽 + 下方整片留白, 状态栏 4213/4213 · FOLLOW)

## 0. 背景 (为什么做 / 为什么现在)

**落底 = 末行顶到第一行槽 + 下方留白** —— 不是设计意图, 是 POC 期「不追求贴底钳制」
的滚动模型遗留 (T0 探针记录锁在案: `short_file_lands_with_tail_row_at_top_slot_
recording_lock`)。根因是**三张几何各自成立但互不相容**:

| 口径 | 定义 | 位置 |
|---|---|---|
| app「底部」 | `max_top = count − 1` (末行可当首行, 尾部可滚出留白) | `main.rs::max_top` |
| 滚动条几何底 | `count − 可见行数` (拇指贴底时内容正好贴底) | `view.rs::v_scroll` |
| 行绘制起点 | `first = top_row.floor()`, **不夹** | `view.rs:1985` |

跟随钉到 `count−1` 时, 绘制从末行那一行开始 → 单行顶 + 空 (visible−1) 行。
本批 live-tail-follow 把「默认跟随」打开, 让这个形态从「按 f 才见」变成「开箱即见」;
短文件形态 (验收 9) 与它是同一根因。

**Why now**: 触发器判据成立 (用户实机判不可接受), 按原 plan R1 约定「不混进维护批,
另立本小 spec」。

## 1. Objective

**用户故事 (tail -f 心智)**: 我打开一个正在被写入的日志, 最新的 N 行**贴满视口
底部** (空白在上, 不在下); 拖滚动条到底 = 内容底对齐视口底; 短文件打开整页可见。

**成功的样子**: 跟随态视口永远被内容填满; 滚动条几何底与 app「底部」**同值**;
短文件 (count ≤ 可见行) 落顶且 FOLLOW 在。

## 2. 范围与 D 裁决

### D1 视口行数探针 (机制; 零框架改动) 【核心】

App trait 无窗口/布局回调 (`AnimationCtx` 只有 now/elapsed), 框架事件也不下发
resize 到组件树 —— 框架侧通道不通 (备选见 OQ1)。取**产品内共享探针**:

- `Arc<AtomicU32>` 由 `LogApp` 持有 (构造即建, 初值 **1**), 经 `view()` 传给
  `LogView` (新构造口; `LogView::new()` 供独立测试保留, 内部自建一次性探针);
- `LogView::paint` 在算出 `list_h` 处写入 `visible = max(1, (list_h / ROW_HEIGHT)
  .floor())` —— 每帧如实上报, 零事件依赖, 缩窗扩窗自愈;
- `LogApp::max_top()` 读探针。**初值 1 的两重意义**: ①生产首帧前 = 旧口径
  (count−1), 无行为突变; ②既有 app 层测试不跑 paint, 默认 1 使全部旧断言数值
  不变 —— 改判面归零 (新语义测试显式写探针)。

### D2 「在底部」的唯一新定义

`max_top() = display_count.saturating_sub(visible)` (sat 0; **不再 −1**)。

- 两界合并: 滚动条几何底 `count−visible` 与 app 底**同值** —— `Msg::ScrollTo`
  的 `at_bottom` 旗与 `at_bottom_now` 的 hint 位**保留作防御** (语义冗余但无害);
- **tick 每帧钳 top**: `if cur_top() > max_top() { set_top(max_top()) }` ——
  扩窗使 max_top 收缩时, 旧 top 一帧内自愈 (不靠任何输入事件触发);
- 谓词 `at_bottom_now` 结构不变 (只跟随 max_top 新值)。

### D3 全路径自动走新底 (语义不动, 数值换口径)

钉底 (`pin_bottom`) / GotoEnd / 跟随钉尾 / rebuild 适配 / 恢复跟随谓词 —— 全部
经 `max_top()`, 零逐点改。**例外核实与改造 (plan 阶段)**:
`merge_view::append_source` 内部 `if self.follow { self.pin_tail() }` 直设
`top_row = row_count−1` (merge_view.rs:797), 绕过 app 口径 → 方案: `MergeState`
加 `viewport_rows` 镜像 (app 在进合并/每帧同步探针值), `pin_tail` 改
`top_row = row_count.saturating_sub(viewport_rows)`。

### D4 短文件

`count ≤ visible` → `max_top = 0` → fresh 打开落 0 + 全文件可见 + FOLLOW 在
(原验收 9 的「末行顶首行」形态消失)。T0 记录锁**保留但改注**: 它记录的仍是
view 层「给定 top=count−1 的绘制形态」(view 不夹 first, D5 不动), 只是 app 层
从此**不再产生**这个 top —— 锁的形态价值转为 view 层表征。

### D5 不动 (边界)

- 行绘制 `first` 不夹 (view 层) —— 修在源 (app 不再产生越界 top), 不在尾;
- 选择/复制/展开/过滤/搜索语义零触碰; `Msg::ScrollTo` 字段结构不删;
- `at_bottom` 旗 / `at_bottom_now` 的 hint 位保留 (见 D2)。

## 3. 改动面

`src/main.rs` (探针字段 + max_top + tick 钳 + view() 传探针) / `src/view.rs`
(LogView 持探针, paint 写入; `new()` 兼容) / `src/tests.rs` (新锁) /
`src/merge_view.rs` (viewport_rows 镜像 + pin_tail, plan 核)。**目标零框架/引擎
改动** (D1 选型即为此); 若 build 中撞出硬墙, 回 Open Q1 重谈。

## 4. Success Criteria (机器判据)

1. 探针=30、100 行、follow → `cur_top() == 70` (且真画一遍: 列表区槽 0..29 全有字形);
2. 短文件 10 行、探针 30 → `max_top() == 0`, fresh 打开落 0, follow 在 (A/B: 换回 count−1 红);
3. 贴底位滚轮上滚**第一格即动** (`top 70 → 69`; 旧模型从 99 起步的第一格是死区);
4. 拖滚动条到底 → `top_row_at(拇指底) == max_top()` (两界合并断言; A/B 摘 D2 红);
5. 缩窗探针 30→10 → max_top 变大、top 不动; **扩窗** 10→30 (top 由 90 越界) →
   tick 一帧钳至新 max (A/B 摘 tick 钳 → 精确红);
6. 跟进中扩窗 → 钳后 follow 保持 (钉底自愈);
7. 合并跟随钉尾落**视觉底** (viewport_rows 镜像生效; A/B 摘镜像红);
8. 全量测试绿; **探针初值 1 ⇒ 既有 app 层断言数值不变**, 改判面逐条注明 (预期
   仅 merge pin 相关个别); `Cargo.lock` 零变化。

## 5. 人工验收 (实机)

1. `live-1k.jsonl` + logfeed 跟随 —— 最新行贴**视口底**, 不再顶首行; FOLLOW 在;
2. 拖滚动条到底 —— 内容底与视口底对齐, 无下方留白;
3. 拖动窗口改大小 (缩/扩各一次, 跟随中) —— 不露白、不跳, FOLLOW 保持;
4. `short-10.log` 打开 —— 十行整页可见 + FOLLOW 在;
5. live-tail-follow 原验收 1–3 判据回归 (上滚脱钉/回底重钉/搜索不被拽) 不变。

## 6. Testing Strategy

- 探针是「共享可变通道」, 测试纪律: app 行为测试用 `app.viewport.store(n)` 显式
  立态 (确定性); paint 行为测试独立构造探针断言写入值; 两者交界 (tick 钳) 用
  「store 新值 → 手调 tick 路径 → 断言钳后 top」。
- 表驱动 + A/B 精确红 (D2 换口径/ D2 tick 钳 / D3 merge 镜像各一红)。
- T0 记录锁: 仅改注释 (形态不变), 断言零动。

## 7. Boundaries

- **Always**: 三件套; A/B 红; 中文注释; 探针读写都走单点 (`max_top` 读 /
  paint 写), 不留第二处 `count−1` 口径。
- **Ask first**: 任何框架/引擎改动 (D1 选型的意义就是不用)、动 view 行绘制夹取、
  动选择语义。
- **Never**: 弱化既有锁; 改数据格式; 在测试里靠真窗口跑 paint。

## 8. Out of Scope (Deferred)

- 平滑滚动动画; 滚动条指示器改版; 横向滚动的同类钳制 (横向 `x_offset` 已有自身
  几何, 无用户反馈, 不动); 合并 `pin_tail` 之外的 MergeState 内部越界点 (如
  书签位次越界) —— 若撞出另记。

## 9. Open Questions

1. **机制备选**: 若实现中共享探针被判不可接受 (house 口味偏 Msg 流), 备选 =
   框架加「布局尺寸事件下发到组件树」→ LogView 经 `event` 发 `Msg::ViewportRows`
   (需 danqing 改动, 且有「resize 后无事件则一帧滞后」的形态) —— 默认**不走**,
   出现硬墙再谈。
2. **探针初值语义**: 初值 1 保旧口径是测试便利与生产安全的折中, 若认为「首帧前
   旧语义」不可接受, 可改初值 40 (经验值) 但会牵动既有断言面 —— 推荐维持 1。
3. `merge_view::pin_tail` 改造形态 (镜像字段 vs 调用方后钳) 由 plan 实测择小者。

## 10. 实现记 (build 阶段回填, 2026-12-14)

- **T1 探针管道 + 视觉底口径**: `Arc<AtomicU32>` **毫行定点**探针 (LogApp 持有、
  `with_viewport` 注入; `LogView::new()` 降为 `#[cfg(test)]` —— 生产建树唯一走
  注入口)。paint 写入 `round(list_h/ROW_HEIGHT ×1000).max(1000)`。
  **毫行是 build 中发现的修正**: 滚动条几何用小数可见行 (`list_h/ROW_HEIGHT`
  不取整), 整数行探针会与条底差半行 ——「无下方留白」判据过不了; 毫行与几何
  同式, 两界严格合并。`max_top = max(0, count − probe/1000)`; `clamp_top`
  签名改 `(top, max_top: f64)`, 五调用点全换视觉底。
- **T2 tick 自愈**: tick 首部钳 top 到视觉底 (扩窗一帧自愈; 路由访问器覆盖
  单文件/合并双工作区)。T0 记录锁改注: 形态保留为 view 层表征, 钳在源。
- **T3 合并镜像** (OQ3 择「镜像字段」): `MergeState.viewport_rows: f64`
  (默认 1.0 = 旧口径) + `pin_tail` 钉视觉底 (选中仍末行); `apply_merge_outcome`
  入口钩显式写镜像, tick 逐帧续写。
- **A/B 红全验 (实现前精确红)**: 短文件 9.0≠0 / 滚轮 99≠70 / tick 90≠70 /
  合并 8≠4; paint 探针锁为管道锁 (编译红面), 附两界合并断言 (条底 == app 口径
  ±1e-3)。
- **对账**: 540 → **545** 全绿 (186 lib + 345 main + 11 genlog + 3 keygen);
  改判仅 `clamp_top_bounds` 一支 (签名换视觉底, 断言语义不变); clippy 0 / fmt 过;
  **本批 `Cargo.lock` 零变化** (树上 lock 的 repin 改动属并行会话, numstat 恒 3/1)。
- 人工验收五条待用户实机 (`short-10.log` 的「短文件整页可见」由本批兑现)。

- **review 并账 (2026-12-14, 双路评审均 REQUEST CHANGES → 全修)**:
  **红队 REQUIRED ×2 (真 bug)** —— ① **tick 自愈单向**: 跟随态缩窗 (max_top
  变大) 不重钉, 最新行滚出视口且静态文件永不恢复 → tick 改「跟随时每帧钉回
  视觉底 (涨缩都自愈), 非跟随只收敛越界」; ② **短文件滚动静默重燃 FOLLOW**
  (count ≤ 可见行时谓词恒真, 滚一下画面不动却开跟) → `ScrollRows` 加
  「真滚动 / 显示集溢视口」闸。**五轴 REQUIRED** —— ① v_scroll 契约注释仍写
  旧口径; ② 两界缝隙旧措辞 5 处 (ScrollTo 枚举 / `at_bottom_now` / ScrollTo 臂
  / v_scroll 契约 / `top_row_at` 越界举例) → 全部改「两界已合并 (D2),
  hint 仅毫行浮点防御」; ③ tick 镜像无锁 → 补
  `merge_tail_append_pins_visual_bottom_after_viewport_change` (A/B 摘镜像 →
  7≠5 精确红)。**Optional 采纳**: ScrollRows 只在真滚动时改选中 (底位按 ↓
  不把 pin 定的末行选中漂到首可见行 —— 红队#3); `pin_tail` 注明「公式须与
  `max_top` 同式」(两处真身); 基线锁注释补「两界已同值, 本锁转 hint 防御
  回归」; todo 锁名与 paint 锁 A/B 注释纠正。**+3 锁**
  (`wheel_on_short_file_keeps_manual_unfollow` /
  `merge_tail_append_pins_visual_bottom_after_viewport_change` /
  `follow_pins_fill_viewport_with_glyphs`) + tick 锁补 follow 缩窗/非跟随
  缩窗两腿。**记账不修**: ① tick 每帧 `max_top→display_count` 在宽过滤下
  O(命中数) 二次成本 (paint 已算一次; 已知取舍, 缓存留给将来); ② 探针滞后
  一帧的固有窗口 (启动带参首帧 / 窗口跳变首帧 ≤16ms 旧形态 —— D2 选型代价,
  人工验收 3 目测); ③ `pin_tail` 与 `max_top` 同式两处真身 (注释互指, 不消重)。
  **对账**: 545 → **548** 全绿 (186 lib + 348 main + 11 genlog + 3 keygen);
  clippy 0 / fmt 过; `Cargo.lock` 零变化维持。
- **人工验收 (2026-12-14 用户实机: 五条全过, 「验收通过」)** —— 视口填满/条底对齐/
  双向缩放自愈/短文件整页/原判据回归全过; 步骤见 `docs/acceptance-runbook.md` §3 B 组。
- **code-simplify (2026-12-14): 判定不动 (不为动而动)** —— 候选 ① tick 复用探针
  读值: 不采 (会引入第二份 `max_top` 公式); ② follow 三写形 (`sync_follow` /
  `unfollow_reading_intent` / 生命周期直写) 合一: 不采 (谓词/意图/生命周期三种
  语义, 合并浊化)。review 轮已收口重复形状 (`unfollow_reading_intent` 四调用收口,
  `clamp_top` 编译强制全改), 本批无进一步行为零变化的简化项。
