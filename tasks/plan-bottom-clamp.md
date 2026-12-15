# plan-bottom-clamp: 贴底钳制 — 实施计划

> Source spec: docs/specs/SPEC-bottom-clamp.md
> 作者: 十四叔 · 日期: 2026-12-14 · spec 已批 (OQ 按推荐收: 共享探针 / 初值 1 / merge 形态 plan 择小)
> 测试基线: **540 绿** (2026-12-14 全量实测); 本批只增不减

## 0. plan 阶段核实记录 (spec 未定的事实)

1. **建树点**: `main.rs:1538` `Node::fill(view::LogView::new(), 1)` —— view() 一次性
   建树, 探针经 `LogView::with_viewport(self.viewport.clone())` 传入 (view() 持 &self)。
2. **paint 写入点**: `view.rs:1901-1903` (`rows_top`/`list_h` 就位, 行循环/空态分支
   之前) —— 写入每帧必达, 空态也如实上报。
3. **`clamp_top` 五调用点**: main.rs:1050 (toggle_expand 钳) / 1363 (ScrollRows) /
   1372 (ScrollTo) / app_filter.rs:230 (jump) / 332 (merge 跳书签, `crate::clamp_top`);
   独立单测 tests.rs:2150-2153。**签名带口径变更** (`line_count` → `max_top: f64`),
   五调用点全部改传**视觉底**, 单测同步改判 (注明)。
4. **MergeState**: 字段尾 `follow` (392), `from_outcome` 字面量 (399-414) —— 加
   `viewport_rows: u64` (初值 1); `pin_tail` (merge_view.rs:688) 与
   `append_source` 内部调用点 (:797-798)、`apply_merge_outcome` 钩 (:app_merge)。
5. **tick**: main.rs `fn tick(&mut self, _ctx: &AnimationCtx)` —— 首部加钳 top +
   merge 镜像; `AnimationCtx::new(now, elapsed)` 是 pub API, 测试可直调 tick。
6. **探针初值 1 = 旧口径** (`max_top = count−1`) ⇒ 既有 app 层断言默认不变;
   待核面: grep tests 里 `.tick(` 调用与依赖 max_top 数值的断言 (T2 起手盘点)。

## 1. 设计形 (Approach)

```
LogView::paint ──store(visible)──→ Arc<AtomicU32> ──load()──→ LogApp::max_top()
        ▲                        (LogApp 持有, view() 克隆传入)              │
        │                                                                 ▼
        └── LogView::new() 独立测试自建一次性探针 ◄── tick 每帧：钳 top + merge 镜像
```

- `max_top() = display_count.saturating_sub(viewport_rows())`; `viewport_rows() =
  probe.max(1)`; **零框架/引擎改动** (目标)。
- 两界合并后 `clamp_top(top, max_top)` 单一公式; ScrollTo 的 at_bottom hint 保留防御。
- tick 首部: `let max = self.max_top(); if self.cur_top() > max { self.set_top(max); }`
  (路由访问器 ⇒ 单文件/合并双工作区一钳全覆盖) + `merge.viewport_rows = probe` 镜像。

## 2. 切片序 (T1→T2→T3→T4 串行)

### T1 探针管道 + 新底口径 (D1/D2/D4 核心)
- `LogApp.viewport: Arc<AtomicU32>` (初值 1, 构造器字面量加字段); `viewport_rows()`/
  `max_top()` 新形; `LogView` 加字段 + `with_viewport()` (现有 `new()` 改为
  `Self::with_viewport(Arc::new(AtomicU32::new(1)))`); paint 写入; 建树点换 ctor。
- 新锁: `paint_reports_visible_rows_to_probe` (真画一遍断言探针值 = list_geom 推导);
  `short_file_opens_full_page_and_follows` (10 行 + 探针 30 → top 0, follow 在;
  A/B: max_top 回 count−1 → top 9 精确红)。
- Files: `src/main.rs` / `src/view.rs` / `src/tests.rs`

### T2 钳制面换口径 + tick 自愈 (D2/D3)
- `clamp_top` 签名改 `(top, max_top: f64)`; 五调用点改传视觉底 (merge 跳书签处
  先 `let max = self.max_top()` 再进 merge 借用); 单测改判; tick 首部加钳 top;
  T0 记录锁**改注**(形态不变, app 层不再产生)。
- 起手盘点: grep `.tick(` 于 tests + `max_top` 相关断言清单 (改判逐条注明)。
- 新锁: `wheel_from_visual_bottom_moves_first_notch` (探针 30/100 行/follow →
  钉 70; ScrollRows(−1) → 69 即动; A/B: 摘 D2 → 98 红);
  `tick_clamps_top_after_viewport_grows` (探针 10→top 90; 改 30; tick → 70;
  A/B: 摘 tick 钳 → 90 红); `scrollbar_visual_bottom_equals_app_max_top`
  (v_scroll 的 top_row_at 拇指底 == count−探针, view 测试区)。
- Files: `src/main.rs` / `src/app_filter.rs` / `src/view.rs`(T0 注) / `src/tests.rs`

### T3 合并镜像 (D3 例外)
- `MergeState.viewport_rows: u64` (初值 1) + `pin_tail` 改视觉底;
  `apply_merge_outcome` 钩先 `fresh.viewport_rows = self.viewport_rows()` 再 pin;
  tick 里镜像 (`m.viewport_rows = probe`)。
- 新锁: `merge_follow_pin_lands_visual_bottom` (9 行时间线 + 探针 5 → 入口钉
  m.top_row == 4; A/B: 摘镜像 → 8 红)。
- Files: `src/merge_view.rs` / `src/app_merge.rs` / `src/main.rs` / `src/tests.rs`

### T4 收尾对账
- 全量三件套 (fmt/clippy/test) + 基线对账 (540+N−M 改判注明); `Cargo.lock` 零
  变化核对 (注意: 工作树里 lock 的 repin 改动属并行会话, 对账只看本批是否新增);
  spec 实现记回填 (含探针初值语义 / A/B 记录 / 人工验收 5 条状态); 父 spec
  `SPEC-live-tail-follow` 验收 9 已挂 delta 指针。
- Files: `docs/specs/SPEC-bottom-clamp.md` / `tasks/todo-bottom-clamp.md`

## 3. 风险与对策

| # | 风险 | 对策 |
|---|---|---|
| R1 | 生产首帧前探针=1 (旧口径) 的过渡 | 首帧即 paint 写入; 打开/重建是异步交卷, 落地时探针早已到位; 记录在实现记 |
| R2 | `clamp_top` 签名改动的调用点漏改 | 五调用点审计 (§0-3) + 编译器强制 (签名变更必全改) + 单测改判注明 |
| R3 | tick 钳与 follow 的交互改坏钉底 | 钳只调 top 不动 follow; L5 锁 + 既有 follow 锁族复核 |
| R4 | 探针跨线程可见性 | 全在 UI 线程 (paint/tick/事件), Relaxed 足够; 注释写明 |
| R5 | 既有断言被 max_top 数值漂移波及 | 初值 1 保旧口径; T2 起手 grep 盘点, 超 5 条改判停下回报 |
| R6 | merge 镜像只期一帧滞后 | 入口钩显式写一次 + tick 逐帧镜像; 锁钉入口值 |

## 4. 验证检查点

- 每 T: fmt + clippy (-D warnings) + 全量测试绿;
- T2/T3 各做 A/B 摘除红 (摘 D2 口径 / 摘 tick 钳 / 摘 merge 镜像) 记录在案;
- 提交前: 基线 540 对账 (新增 N / 改判 M 逐条列); 本批零框架改动复核
  (`git diff --stat` 只应包含 src 六文件 + 文档)。
