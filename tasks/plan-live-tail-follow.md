# plan-live-tail-follow: 实时追新自动钉底 — 实施计划

> Source spec: docs/specs/SPEC-live-tail-follow.md
> 作者: 十四叔 · 日期: 2026-12-13 · spec: `docs/specs/SPEC-live-tail-follow.md` (已批, D1-A + D4 同批)
> 流水线位置: plan → build → review → code-simplify
> 测试基线: **521 绿** (2026-10-07 提交前实测); 本批只增不减 (打开落点改判类逐条注明)

## 0. plan 阶段核实记录 (spec 未定的事实, 全部已回填 spec)

1. **访问器已工作区感知**: `cur_top`/`set_top`/`cur_selected`/`set_selected`/`display_count`
   均路由 merge/single (`main.rs:907-969`) —— follow 读写**不路由**是全部合并缺口的根源;
2. **合并滚动从不脱钉** (实锤): ScrollRows/ScrollTo 处理器读写单文件 `self.follow`
   (`main.rs:1312`/`1324`), `merge_view.rs` 全文无 `follow = false`;
3. **End 串 flag** (实锤): GotoEnd 写 `self.follow = true` (`main.rs:1348`) 不分工作区;
4. **apply_rebuild 落地 = 重置落顶** (`app_open.rs:239`), spec D1 原「保位」措辞已勘误;
5. **「在底部」两界模型**: app `max_top = count−1` (`main.rs:967`) vs 滚动条几何
   `count−可见行` (`view.rs:213`), 拖拽到底给 `at_bottom` 几何旗 (`view.rs:266`,
   `main.rs:432` 注释之由) —— 判据取 `hint || top >= max_top()`, 滚动几何不动;
6. **行绘制不夹 first** (`view.rs:1985`): 短文件落底 = 末行顶第一行 + 下方留白,
   **既有形态** (今日 End/f 同款), 非本批引入 —— 处置见风险 R1;
7. **`set_top` 调用点 13 处** (审计表见 §2), 无遗漏地归类是 D2 的全部工作量。

## 1. 设计形 (Approach)

三个小件, 零框架/引擎改动, 零滚动几何改动:

1. **follow 路由访问器** `cur_follow()` / `set_follow(bool)` —— 照 `cur_top`/`set_top`
   先例 (`main.rs:935`) 路由 `self.follow` / `m.follow`。现有脱钉点与 End 一旦改走
   访问器, 合并两缺口 (spec D4③) 一次消解。
2. **单点谓词** `at_bottom_now(&self, hint: bool) -> bool = hint || cur_top() >= max_top()`
   —— 判定只住这里 (家族病史: 同判定多处手抄必漂); `hint` 只有 ScrollTo 拖拽带
   (滚动条几何旗), 其余路径传 false 纯数值。
3. **落点迁移**: 移动视口的路径收尾调 `set_follow(at_bottom_now(hint))` —— 逐点按 §2
   审计表迁移; 追加钉底 (`app_open.rs:372`) 与 `pin_tail` **不 sync** (跟随中钉底
   是结果不是导航)。

## 2. `set_top` 调用点归类审计表 (T1 起手逐点打勾, review 对照)

| # | 位置 | 路径 | 落点 | D2 归类 | 迁移动作 |
|---|---|---|---|---|---|
| 1 | `app_filter.rs:106` | 过滤重建 | 0 | 离底 | 脱钉 |
| 2 | `app_filter.rs:134` | 清除过滤 | 0 | 离底 | 脱钉 |
| 3 | `app_filter.rs:209` | 搜索命中跳转 | 命中行 | **算** | `at_bottom_now(false)` |
| 4 | `app_open.rs:239` | apply_rebuild | 0 | 特例 | 在跟→钉底保持; 否则现状落顶+脱钉 |
| 5 | `app_open.rs:299` | apply_fresh | 0→**max_top** | 底 | **D1-A**: 落底+`set_follow(true)` |
| 6 | `app_open.rs:373` | apply_appended 钉底 | max_top | 不 sync | 读 follow 改走 `cur_follow()` |
| 7 | `app_persist.rs:280` | 会话恢复 | 0 | 离底 | 脱钉 |
| 8 | `main.rs:1016` | 合并 toggle_follow | 尾 | 底 | `pin_tail` 后 `set_follow(true)` (路由) |
| 9 | `main.rs:1024` | 单文件 toggle_follow | max_top | 底 | 同上 |
| 10 | `main.rs:1316` | ScrollRows | clamp | **算** | `at_bottom_now(false)` |
| 11 | `main.rs:1329` | ScrollTo | clamp | **算+hint** | `at_bottom_now(at_bottom)` |
| 12 | `main.rs:1341` | GotoStart | 0 | 离底 | 脱钉 |
| 13 | `main.rs:1345` | GotoEnd | max_top | 底 | 重钉 (改走 `set_follow`, 顺手修串 flag) |
| 14 | `main.rs:1826` | (启动/空态? T1 读码归类) | 0 | 待定 | 读码后归类 |

**收口形** (build 时择小者, 二选一): (a) 新 helper `move_top(v, hint)` 包
`set_top + set_follow(谓词)`, 调用点机械替换; (b) 保持 `set_top` 不动, 迁移点各补
一行 `self.set_follow(self.at_bottom_now(h))`。纪律: **判定只在谓词里**, 每点只留
hint 传递。

## 3. 切片序 (T0 并行, T1→T2→T3→T4 串行)

### T0 短文件落底形态探针 (随时可做, 不阻塞)
- paint 级测试: 10 行文件、`top = count−1`, 真画一遍断言行字形数/位置 (直方图
  「真画一遍」先例)。**探针只记录形态不动手**; 若 =「末行顶第一行+下方留白」
  → 落 spec 实现记 + 风险 R1 触发器成立与否写明。
- Verify: 测试绿即探针完成; 结论进 spec 实现记。

### T1 路由访问器 + 谓词 + 合并缺口修复 (D4②③)
- `cur_follow`/`set_follow` + `at_bottom_now`; 现有脱钉点 (1312/1324)、End (1348)、
  toggle (1009)、追加 (372) 全改走访问器 → **合并滚动脱钉 + End 不串 flag 修好**。
- 新锁: `merge_scroll_unfollows_merge_follow_only` / `goto_end_in_merge_does_not_touch_
  single_follow` (A/B 摘路由 → 精确红)。
- Files: `main.rs` / `app_open.rs` / `tests.rs`。

### T2 D1-A 打开落底默认钉底
- `apply_fresh`: `set_top(max_top()) + set_selected(末) + set_follow(true)`。
- 起手盘点既有落点断言 (grep `cur_top|follow` 于 tests), 改判清单逐条注明
  (spec §5-9 纪律)。
- 新锁: `fresh_open_lands_at_bottom_and_follows` (A/B 摘默认跟 → 精确红)。
- Files: `app_open.rs` / `tests.rs`。

### T3 D2 全路径迁移 (审计表 #1-4, #7-14)
- 逐点按 §2 归类迁移 + 新锁:
  - `scroll_back_to_bottom_reengages_follow` (滚轮/滚动条双姿势, 摘重钉 → 红)
  - `search_jump_away_unfollows_and_append_does_not_yank` (摘导航脱钉 → 红)
  - `goto_start_unfollows` / `filter_rebuild_unfollows`
  - `rebuild_keeps_follow_and_pins_tail` (摘 rebuild 适配 → 红)
  - 谓词边界单测 (`at_bottom_now`: hint 真/假 × 数值底/非底 2×2)。
- Files: `main.rs` / `app_filter.rs` / `app_open.rs` / `app_persist.rs` / `tests.rs`。

### T4 收尾
- 状态栏随动核查 (每个 `set_follow` 路径不漏 `refresh_status`; 交互反馈硬规则);
- 三件套全绿 + 基线复核 (521 + 新增 − 改判注明); spec 实现记回填 (含 T0 结论、
  收口形选择、过滤语义记录)。

## 4. 风险与对策

| # | 风险 | 对策 |
|---|---|---|
| R1 | 短文件落底 = 末行顶第一行+留白 (T0 探针确认后) 由 D1-A 变**默认可见** | 先例: 滚动几何两界模型是既定裁决不动。**触发器**: 人工验收 9 用户判不可接受 → 另立「贴底钳制」小 spec (动 view 几何, 三源一体纪律); 本批只记录不混修 |
| R2 | 过滤重建落顶 = 脱钉, 「过滤后继续追新」要多滚一下 | 规则一致优先 (落点唯一决定); 人工验收 7 显式验证; 用户否 → 后续微调另裁 |
| R3 | 13 处迁移漏点 → 判据静默失效 (家族病史) | §2 审计表逐点打勾进 commit 说明; A/B 红覆盖每族; review 阶段对照表复查 |
| R4 | 合并滚动条双发射路径 (`view.rs:2713`/`2951`) 归类错 | T1 读码确认两路径的 `at_bottom` 来源同 `VScroll::at_bottom`, 谓词只认旗不认路径 |
| R5 | 改判既有断言波及面超预期 | T2 起手先出改判清单再动手; 超 5 条则停下回报 |

## 5. 验证检查点

- 每 T: `cargo fmt` + `cargo clippy --all-targets -- -D warnings` + `cargo test` 全绿;
- T3 完: follow 锁族全量跑一遍 (新旧合计 ≥12 条), 摘判定 A/B 红逐条验过;
- 提交前: 521 基线对账 (新增 N / 改判 M 逐条列), 无 patch 态 `--locked` 构建过
  (本批零框架改动, lock 不应有任何变化 —— 变了就是出了错)。

## 6. Open Decision (plan 门上裁, 括号内推荐)

1. **R1 触发器前移?** 即 T0 探针确认短文件形态难看时, 是否顺手做贴底钳制?
   **推荐: 不做** —— 动滚动几何是另一个 spec 的量 (三源一体/两界不变量全要动),
   维护批不混修; 人工验收 9 触发器兜底。
2. **过滤语义** (R2): 落顶=脱钉规则一致 (**推荐**) vs 过滤重建保持跟随 (tail -f | grep)。
