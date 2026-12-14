# plan-window-resize: 无边框窗口边缘拖拽缩放 — 实施计划

> Source spec: docs/specs/SPEC-window-resize.md
> 作者: 十四叔 · 日期: 2026-12-14 · spec 已批 (OQ 按推荐收: 6px 条带 / lock 待
> repin 会话收口 / `edge_resize` 命名)
> 测试基线: danqing 侧以 T1 起手实测为准; danqing-log **548 绿** (2026-12-14)

## 0. plan 阶段核实记录

1. **winit 0.30.13** 含 `Window::drag_resize_window(ResizeDirection)` + 8 向
   `ResizeDirection` (registry 源码实证 `window.rs:1537/1716`)。
2. **产品字面量** `..Default::default()` (`main.rs:2004-2014`) ⇒ WindowConfig 加
   字段零破坏, 产品只加一行。
3. **光标单点**: `Handler::update_cursor` (`handler.rs:680-690`) 每帧重算 + 变才
   设系统 API; 边缘优先插在 `cursor_at` 之前。**无需新增 handler 状态字段** ——
   方向由纯函数在 `update_cursor` 与按下拦截两处各算一次 (O(1))。
4. **按下拦截点**: `window_event` 鼠标块 `convert_event` 之后、弹层/tree 分发之前
   (`handler.rs:~987-1025`)。
5. `WindowConfig` 真身 `window/mod.rs:122-183` (字段+Default 各一处)。

## 1. 设计形

```
window/edge_resize.rs (新模块, 纯函数):
  pub(crate) fn edge_direction(
      cursor: Point, window: LogicalSize<f32>, maximized: bool, enabled: bool,
  ) -> Option<ResizeDirection>
  —— 6px 条带 (角落 8×8 斜向优先); maximized || !enabled ⇒ None; 小窗口不 panic。

handler.rs:
  update_cursor: edge_direction(...) → Some(dir) 时用 dir 的缩放光标 (扩 4 变体),
                 否则既有 widget::cursor_at。
  window_event 鼠标块: 左键按下 && edge_direction → window.drag_resize_window(dir),
                 整事件吞掉 (不分发/不 dismiss 弹层)。
event.rs: CursorIcon += EwResize/NsResize/NwseResize/NeswResize; winit_cursor 映射。
window/mod.rs: WindowConfig += `edge_resize: bool` (默认 false)。
danqing-log main.rs: `edge_resize: true,` 一行。
```

## 2. 切片序 (T1→T2→T3→T4)

### T1 (danqing) 纯函数 + 光标枚举 + 映射
- 新 `src/window/edge_resize.rs` (`pub(crate) fn edge_direction` + 表驱动测试):
  9 区矩阵 (4 边/4 角/内部) × 两种窗口尺寸; 角落 8×8 优先斜向; 6px 边界值精确
  (恰在边界); 极小窗口 (如 10×10、3×3) 不 panic; maximized/enabled 门禁。
- `event.rs` CursorIcon 四变体 (doc: 边缘缩放形) + `winit_cursor` 四臂 + 映射单测。
- Verify: danqing `cargo test` (基线实测 +新增) 全绿; clippy 0; fmt。
- Files: danqing `src/window/edge_resize.rs`(新) / `src/window/mod.rs`(挂 mod) /
  `src/event.rs` / `src/window/handler.rs`(winit_cursor 臂)

### T2 (danqing) Handler 接线
- `update_cursor` 边缘优先; 按下拦截 (`drag_resize_window` + 吞事件); 需取窗口
  逻辑尺寸 (`last_real_size / scale`) 与 `is_maximized`。
- Verify: 全量测试绿 —— **edge_resize 默认 false ⇒ 新增分支全部不可达, 存量零
  回归** (可达性变化的唯一来源是配置); clippy/fmt。
- Files: danqing `src/window/handler.rs`

### T3 (danqing-log) 产品接线 (patch 态验证, lock 不动)
- `main.rs` 配置加 `edge_resize: true,`。
- **验证前备份 lock** (并行 repin 会话的未提交改动在此): `cp Cargo.lock <临时>`
  → `cp tools/local-patch.toml .cargo/config.toml` → `cargo test` (548 绿)
  → `rm .cargo/config.toml` → **从备份恢复 Cargo.lock** (patch 态测试会把 lock
  改写回 path 记录 —— 家法: patch 开着时的 lock 不是提交态)。
- Verify: 548 绿; 恢复后 `git diff Cargo.lock` 与备份前逐字节一致 (repin 会话
  改动原样保留)。
- Files: `src/main.rs`

### T4 收尾
- 两仓三件套; 对账 (danqing 新增测试数 / danqing-log 548 不变);
  spec 实现记回填 (含 OQ1 条带实测值/OQ2 lock 排序执行状态)。
- **跨仓收口 (待 repin 会话)**: danqing commit+push → danqing-log
  `cargo update -p danqing` + lock 复钉 (顺带收编 repin 改动, 届时注明) →
  产品提交。本批完成时这两步挂起, 不擅自做。

## 3. 风险与对策

| # | 风险 | 对策 |
|---|---|---|
| R1 | 边缘条带抢控件点击 (6px) | 标准代价已写明; 人工验收 5 专验条带外控件照常 |
| R2 | 拖拽在无边框窗口的 OS 行为差异 | winit 公共 API; 人工验收 1-4 兜底; 异常回 OQ1 调条带而非改机制 |
| R3 | T3 的 patch 态测试改写 lock (repin WIP 丢失) | 备份→恢复→逐字节核对 (§2 T3 步骤) |
| R4 | 极小窗口方向计算 panic | 纯函数矩阵含 3×3/10×10 用例 |
| R5 | 存量产品 (pomodoro) 字面量破坏 | `..Default::default()` 共识; pomodoro 复钉时补一行 (另记, 不在本批) |

## 4. 验证检查点

- T1/T2: danqing 三件套绿 (基线以实测为准, 只增不减);
- T3: danqing-log 548 绿 (patch 态) + lock 逐字节复原;
- 人工验收 7 条 (spec §5) 全走后收批。
