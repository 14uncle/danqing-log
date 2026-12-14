# plan-live-tail-liveness: 追新心跳与卡死可辨 — 实施计划

> Source spec: docs/specs/SPEC-live-tail-liveness.md
> 作者: 十四叔 · 日期: 2026-12-14 · spec 已批 (OQ 1–4 按推荐收)
> 测试基线: danqing-log **548 绿** (2026-12-14, patch 态)

## 0. plan 阶段核实记录

1. **时钟来源**: `AnimationCtx { now: Instant, elapsed: Duration }` (`danqing/src/app.rs:20-25`)
   已够用 —— 心跳秒表用 `ctx.elapsed` (累计运行时长), 断档检测用 `ctx.now`。
   **产品 Cargo 无 chrono** (零新依赖家法): 本地墙钟时间要 `GetLocalTime`/
   时区 API (需给 windows crate 加 feature), **不为一个心跳引** → 秒表取
   「累计运行时长 HH:MM:SS」, 与墙钟形状相同、语义自明 (spec D2 按此收敛,
   OQ1 同步记录)。
2. **跟随态读数单点**: `cur_follow()` 已路由单文件/合并
   (SPEC-live-tail-follow T1 收口) —— 心跳门禁一处读它, 无需分工作区分叉。
3. **`refresh_status` 三个早退分支** (`app_status.rs:74`): 合并 / loading /
   单文件常态 —— 心跳段要挂三处, 只挂常态会漏追平期与合并视图。
4. **失败点仅两处** (`app_open.rs`: stat `Err` :21 / append `Err` :57);
   合并路已有 `stale` → `· 断流 N 源` 的**立即标记**语义, 本批不改它
   (改成阈值属回归), 受阻阈值只作用于单文件 (spec SC4 按此收敛)。
5. **构造器单点**: `new_empty()` 委托 `new_empty_at()` (`main.rs:615-620`),
   新字段初始化只加一处; 测试夹具自动继承。
6. **`tick` 驱动面**: 可见态经 `render_frame` 每帧调 (`handler.rs:772`);
   隐藏态经 `about_to_wait` 调 (`:1228`), **生产实走 `WaitUntil(100ms)`**
   (`:1323-1331` 的 `control_flow_for_current_state`) ⇒ 隐藏期 tick 以 ~100ms
   密度继续。`ControlFlow::Wait` 分支只出现在按模式构造的测试路径 (`:1807`)。
   (review 勘误: 初版写「隐藏态走 Wait、tick 稀疏」——前提据错, 结论不变。)
7. **logfeed 现有选项**: `target --interval --lines --count --format
   --rotate-every --seed` (`tools/logfeed.py:102-108`); 新选项必须默认 off。

## 1. 设计形

```
main.rs (LogApp):
  heartbeat_sec: u64           // 心跳秒表当前值 (秒)
  last_tick: Option<Instant>   // 断档检测
  last_phase: &'static str     // 卡顿日志指认用的阶段名, 常态 "idle"
  tail_fail_streak: u32        // 追新受阻连续失败计数 (单文件)
  debug_stall_ms: Option<u64>  // LOGLENS_DEBUG_STALL_MS 验收闸 (一次性)

  fn heartbeat_tick(&mut self, now: Instant, elapsed: Duration)   // tick 首行调用
    - 断档: prev → gap > 1s ⇒ log::warn (含 last_phase); 更新 last_tick
    - 秒表: sec = elapsed.as_secs(); 与 heartbeat_sec 异且 cur_follow() ⇒ refresh_status()
    - 调试卡顿: debug_stall_ms.take() ⇒ 置阶段 "debug_stall" + sleep

app_status.rs:
  fn heartbeat_segment(&self) -> String   // " HH:MM:SS" (cur_follow() 为假 ⇒ "")
  三处分支 (合并/loading/单文件) 各追加心跳段;
  单文件 + tail_fail_streak >= TAIL_FAIL_ALERT ⇒ 追加 " · 追新受阻"

app_open.rs (poll_growth):
  阶段标记 tail_stat / tail_append / tail_filter / tail_levels / rebuild;
  失败 ⇒ tail_fail_streak += 1 (跨阈值边界时 refresh_status);
  任意成功 (含未变化) ⇒ streak 非零时清零 + refresh_status;
  total > 50ms ⇒ log::info!("perf tail_poll: stat=..ms append=..ms land=..ms rows+=..")

tools/logfeed.py:
  --burst MIB       每拍整块写入 MIB 兆行 (默认 0 = 关)
  --giant-line BYTES 单行巨行 (默认 0 = 关)
```

## 2. 切片序 (T1→T2→T3→T4→T5)

### T1 心跳秒表 (spec D2 / SC1–3)
- 字段 `heartbeat_sec`; `heartbeat_tick` 的秒表半段 (断档/调试卡顿留 T3);
  `refresh_status` 三分支挂心跳段; 纯函数 `heartbeat_text(secs) -> String`。
- 口径: 单文件 `· FOLLOW 00:12:34`; 合并 `· 跟随 00:12:34` (既有标签不动)。
- 锁: 格式表驱动 (0 / 3661 / 超 24h) ; 跟随态出现 / 非跟随不出现;
  秒变才刷 (A/B 摘 tick 内秒刷 → 串停在旧秒); 合并 `m.follow` 同锁。
- Files: `src/main.rs` / `src/app_status.rs` / `src/tests.rs`

### T2 追新受阻 (spec D3 / SC4)
- `tail_fail_streak` + 两处失败点自增 + 成功清零 (含未变化);
  `TAIL_FAIL_ALERT = 8`; 跨阈值边界才 `refresh_status` (不逐轮刷)。
- 锁: 表驱动 7 次不报 / 第 8 次报 / 一次成功清零 (A/B 摘清零 → 红);
  合并路**不改** —— 断言既有 `· 断流 N 源` 仍在 (防误伤)。
- Files: `src/app_open.rs` / `src/app_status.rs` / `src/main.rs` / `src/tests.rs`

### T3 诊断打点 (spec D4 / SC5 + OQ4)
- `last_tick` / `last_phase`; 断档 > 1s ⇒ `log::warn!` 含 gap 与阶段;
  纯函数 `stall_gap(prev, now) -> Option<Duration>` (可注入 Instant)。
- 阶段标记铺各处; tick 收尾置 `post_tick` (review 并账改为两层归因: 帧内本体
  耗时用当时阶段名, 跨帧 gap 只覆盖渲染/等待面)。
- `LOGLENS_DEBUG_STALL_MS` (默认无): 一次性置阶段 "debug_stall" + sleep;
  生产 / 测试未设时零分支。
- `perf tail_poll` 仅在 total > 50ms 且本轮有动作时打。
- 锁: `stall_gap` 表驱动 (None / 999ms / 1001ms); 阶段默认 "idle";
  环境变量未设时 debug 路径不触发。
- Files: `src/main.rs` / `src/app_open.rs` / `src/tests.rs`

### T4 压测工具 (spec D5 / SC6)
- `logfeed.py`: `--burst MIB` / `--giant-line BYTES`; 默认值 0 = 行为逐字节不变。
- 自测: 不传新选项跑一拍与今天输出同形; 两新选项各跑一拍验字节量级。
- Files: `tools/logfeed.py`

### T5 收尾对账
- `docs/acceptance-runbook.md` 加 F 组 (心跳判读 / 受阻制造 / 调试卡顿 /
  压测协议); spec §10 实现记回填; todo 勾选; CLAUDE.md 状态一行。
- 执行记: 全量测试数 / 人工验收结果 / D5 复现与否。
- Files: `docs/acceptance-runbook.md` / `docs/specs/SPEC-live-tail-liveness.md` /
  `tasks/todo-live-tail-liveness.md` / `CLAUDE.md`

## 3. 风险与对策

| # | 风险 | 对策 |
|---|---|---|
| R1 | 心跳每帧刷串 → 底栏无谓重绘 | 秒变才刷 (SC1 锁死); 非跟随不构造 |
| R2 | 假「卡顿」日志: 隐藏态 (WaitUntil 100ms, 稀疏但有) / OS 模态循环 (拖窗、缩放、文件对话框、托盘菜单) / 系统睡眠 | 上界 30s + 前两帧预热 (review 并账); 模态类在验收手册 F6 写明排除法 |
| R3 | 受阻阈值误报 (轮转间隙 250ms×8=2s) | 8 轮阈值 + 一次成功即清; 人工验收用删文件制造 |
| R4 | 阶段标记漏铺 → 卡顿日志指错阶段 | 5 处入口全铺; 调试卡顿验收直接验 "debug_stall" 一条 |
| R5 | logfeed 新选项破坏既有用法 | 默认 0 全关; 自测逐项比对 |
| R6 | patch 态测试改写 Cargo.lock | 家法常态: 本仓 lock 已是 path 残留, 收口时 `git checkout -- Cargo.lock` + `cargo update` 复钉 |

## 4. 验证检查点

- T1–T3 每片: `cargo test` 全绿 (基线 548 + 新增), clippy `-D warnings` 0, fmt;
- T4: logfeed 手工两跑 (默认 / 压测);
- 人工验收 spec §5 七条 (含 `LOGLENS_DEBUG_STALL_MS` 卡顿演示) 全走后收批;
- D5 压测结论 (复现 / 未复现) 无论哪种都回填 spec。
