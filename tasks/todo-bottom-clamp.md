# todo-bottom-clamp: 贴底钳制 — 任务单

> 作者: 十四叔 · 日期: 2026-12-14 · 依据: `tasks/plan-bottom-clamp.md`

- [x] T1: 探针管道 + 新底口径 (D1/D2/D4 核心)
  - Acceptance: `Arc<AtomicU32>` 探针 (初值 1) 由 LogApp 持有、经 view() 传入
    LogView; paint 写入可见行数; `max_top = count − visible`; `LogView::new()`
    兼容 (自建探针)。
  - Verify: 新锁 `paint_reports_visible_rows_to_probe` +
    `short_file_opens_full_page_and_follows` (A/B 摘口径精确红); 三件套绿。
  - Files: `src/main.rs` / `src/view.rs` / `src/tests.rs`

- [x] T2: clamp_top 换口径 + tick 自愈 (D2/D3)
  - Acceptance: `clamp_top(top, max_top: f64)` 五调用点全换视觉底; tick 首部钳
    top (扩窗一帧自愈); T0 记录锁改注 (形态不变); 既有断言盘点完毕。
  - Verify: 新锁 `follow_pins_visual_bottom_and_wheel_moves_first_notch` /
    `tick_clamps_top_after_viewport_grows` (含 follow 缩窗/非跟随缩窗腿)；
    两界合并断言在 `paint_reports_visible_rows_to_probe` (A/B 红在案); 三件套绿。
  - Files: `src/main.rs` / `src/app_filter.rs` / `src/view.rs` / `src/tests.rs`

- [x] T3: 合并镜像 (D3 例外)
  - Acceptance: `MergeState.viewport_rows` (初值 1) + `pin_tail` 视觉底;
    `apply_merge_outcome` 钩写镜像; tick 逐帧镜像; 合并跟随钉视觉底。
  - Verify: 新锁 `merge_follow_pin_lands_visual_bottom` (A/B 摘镜像红);
    既有 merge 锁 (默认 1 ⇒ 数值不变) 全绿; 三件套绿。
  - Files: `src/merge_view.rs` / `src/app_merge.rs` / `src/main.rs` / `src/tests.rs`

- [x] T4: 收尾对账
  - Acceptance: 基线对账 (只增不减, 改判逐条注明); 本批零框架/引擎改动复核;
    spec 实现记回填; 人工验收 5 条状态记账。
  - Verify: `cargo fmt` + `cargo clippy --all-targets -- -D warnings` +
    `cargo test` 全绿; `git diff --stat` 面核对。
  - Files: `docs/specs/SPEC-bottom-clamp.md` / `tasks/todo-bottom-clamp.md`

---

## 人工验收单 (spec §5 原文五条)

> **全套操作手册**: `docs/acceptance-runbook.md` (§3 B 组; 素材/工具/常见坑同册)。

- [x] 1. live-1k.jsonl + logfeed 跟随 —— 最新行贴视口底, FOLLOW 在
- [x] 2. 拖滚动条到底 —— 内容底与视口底对齐, 无下方留白
- [x] 3. 拖动窗口改大小 (缩/扩各一次, 跟随中) —— 不露白、不跳, FOLLOW 保持
- [x] 4. short-10.log 打开 —— 十行整页可见 + FOLLOW 在
- [x] 5. live-tail-follow 原验收 1–3 判据回归 (上滚脱钉/回底重钉/搜索不被拽) 不变

**人工验收: 2026-12-14 用户实机「验收通过」(五条全过; 步骤见 `docs/acceptance-runbook.md` §3 B 组)。**
