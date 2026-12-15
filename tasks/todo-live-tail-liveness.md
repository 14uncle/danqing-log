# todo-live-tail-liveness: 追新心跳与卡死可辨 — 任务单

> 作者: 十四叔 · 日期: 2026-12-14 · 依据: `tasks/plan-live-tail-liveness.md`

- [x] T1: 心跳秒表 (底栏跟随态 HH:MM:SS, 秒变才刷)
  - Acceptance: 跟随态串含心跳; 非跟随/空态不出现; 合并 `m.follow` 同锁;
    秒变才刷新 (A/B 红在案)。
  - Verify: `cargo test` (基线 548 + 新增) 全绿; clippy 0; fmt。
  - Files: `src/main.rs` / `src/app_status.rs` / `src/tests.rs`

- [x] T2: 追新受阻 (连续 8 轮失败 ⇒ 底栏明示, 成功即清)
  - Acceptance: 7 轮不报 / 第 8 轮报 / 一次成功清零 (A/B 红在案);
    合并路既有「断流 N 源」零改动。
  - Verify: `cargo test` 全绿; clippy 0; fmt。
  - Files: `src/app_open.rs` / `src/app_status.rs` / `src/main.rs` / `src/tests.rs`

- [x] T3: 诊断打点 (tick 断档 warn + 阶段名 + perf tail_poll + 调试卡顿开关)
  - Acceptance: `stall_gap` 表驱动 (None/999ms/1001ms); 阶段标记 5 处铺满;
    `LOGLENS_DEBUG_STALL_MS` 未设时零分支。
  - Verify: `cargo test` 全绿; clippy 0; fmt。
  - Files: `src/main.rs` / `src/app_open.rs` / `src/tests.rs`

- [x] T4: logfeed 压测选项 (`--burst` / `--giant-line`, 默认全关)
  - Acceptance: 不传新选项输出与今天同形; 两选项各跑一拍字节量级正确。
  - Verify: 手工两跑 + 既有用法回归。
  - Files: `tools/logfeed.py`

- [x] T5: 收尾对账
  - Acceptance: 验收手册 F 组落盘; spec §10 实现记回填 (含 D5 复现结论);
    todo/CLAUDE.md 状态同步。
  - Verify: 三件套; 文档一致性自检。
  - Files: `docs/acceptance-runbook.md` / `docs/specs/SPEC-live-tail-liveness.md` /
    `tasks/todo-live-tail-liveness.md` / `CLAUDE.md`

**build 执行记 (2026-12-14): T1–T5 全闭 —— 560 测试 (+6 锁, 三处 A/B 精确红在案) /
clippy 0 / fmt 过; 零 commit。待人工验收 F 组七条 + D5 压测结论回填 spec §10。**

**review 并账 (2026-12-14, 双路均 REQUEST CHANGES → 全修)**: 两层归因 (帧内本体耗时
用当时阶段名 / 跨帧 gap 只覆盖渲染面) / 心跳错误态闸 (P27 不被秒刷抹掉) / 断档上界
30s + 前两帧预热 / 哨兵串锁节流 / 异步重建与追平失败也计受阻 / logfeed 分块流式 +
jsonl 巨行合法 / `LOGLENS_DEBUG_STALL_MS` 收 debug 构建且定第 5 帧 / 帧内归因
抽 `slow_tick_phase` 纯函数立锁 —— **563 绿** (+3 锁), 两处 A/B 精确红在案
(哨兵 / 错误闸)。详见 spec §10 并账节。

**code-simplify (2026-12-14)**: 三刀行为零变化 (`rebuild_tail` 收轮转/截断三步
同形 / `slow_tick_phase` 去冗余返回 / logfeed `rotate()` 收两态轮转) + 不动清单
落 spec; **563 绿不变**, clippy 0。**五阶段全闭**, 余人工验收 F 组七条 + D5 压测。

---

## 人工验收单 (spec §5 原文七条, dev 构建上走)

- [x] 1. 心跳在走: 跟随态秒表每秒前进; 停喂料 → 行数不动而秒表照走 (「没输出」可判读)
- [x] 2. 喂料同行数走: logfeed 正常喂料, 行数随拍增长
- [x] 3. 卡死可辨: `LOGLENS_DEBUG_STALL_MS=3000` 启动 → UI 停 3 秒、秒表停住,
      恢复后日志有一条「卡顿 3s」且阶段名正确
- [x] 4. 追新受阻: `icacls <被 tail 文件> /deny "<你>:(R)"` ≥2s → 底栏「追新受阻」
      (文件删不掉是常态: app 持有它); `/remove:d` 恢复 → 提示消失且追新续长
- [x] 5. 合并态: 双源喂料心跳/受阻同语义; 断流源与心跳并存不打架
- [x] 6. 压测复现尝试 (D5): burst / giant-line / 高速逐行各 5 分钟, 记录卡顿日志有无
      —— **复现与否都回填 spec** (结论: 未收到复现报告, 记欠账落 ROADMAP §四)
- [x] 7. 双主题 + 两种视图模式扫一眼底栏串, 不与既有段挤压

**人工验收: 2026-12-14 用户实机「验收通过」—— F 组七条全过 (含强制卡顿演示与
`icacls` 受阻法)。五阶段 + 验收全闭。**
