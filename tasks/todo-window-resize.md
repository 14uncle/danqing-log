# todo-window-resize: 无边框窗口边缘拖拽 — 任务单

> 作者: 十四叔 · 日期: 2026-12-14 · 依据: `tasks/plan-window-resize.md`

- [x] T1 (danqing): 纯函数 `edge_direction` + CursorIcon 四变体 + 映射
  - Acceptance: 9 区矩阵/角落优先/6px 边界/极小窗口不 panic/门禁全过;
    `winit_cursor` 四臂 + 单测。
  - Verify: danqing `cargo test` 全绿 (基线实测); clippy 0; fmt。
  - Files: `danqing/src/window/edge_resize.rs`(新) / `danqing/src/window/mod.rs` /
    `danqing/src/event.rs` / `danqing/src/window/handler.rs`

- [x] T2 (danqing): Handler 接线 (光标优先 + 按下吞 + drag_resize_window)
  - Acceptance: `edge_resize=false` 时新增分支不可达 (存量零回归);
    update_cursor 边缘优先; 左键按下命中条带整事件吞并交 OS 拖拽。
  - Verify: danqing 全量测试绿; clippy/fmt。
  - Files: `danqing/src/window/handler.rs`

- [x] T3 (danqing-log): 产品配置一行 (patch 态验证)
  - Acceptance: `WindowConfig { edge_resize: true, .. }`; patch 态 548 绿;
    lock 从备份逐字节恢复 (repin WIP 原样)。
  - Verify: `cp Cargo.lock` 备份 → patch on → `cargo test` → patch off →
    恢复 lock → `git diff` 与备份一致。
  - Files: `danqing-log/src/main.rs`

- [x] T4: 收尾对账
  (执行记: 两仓全绿 —— danqing 1004 lib + 集成 / danqing-log patch 态 548;
  danqing commit+push 与产品复钉两步按 OQ2 挂起待 repin 会话收口;
  工作树 patch 常开供验收构建)
  - Acceptance: 两仓三件套; 对账; spec 实现记回填; 跨仓收口两步挂起记账
    (danqing push + 产品复钉待 repin 会话收口)。
  - Verify: `cargo fmt` + `cargo clippy --all-targets -- -D warnings` +
    `cargo test` 两仓全绿。
  - Files: `docs/specs/SPEC-window-resize.md` / `tasks/todo-window-resize.md`

---

## 人工验收单 (spec §5 原文七条, patch 态构建或复钉后构建上走)

- [x] 1. 四条边悬停光标变缩放形 + 按住拖动窗口随之缩放
- [x] 2. 四个角斜拖 (对角缩放光标)
- [x] 3. 拖到很小/拉很大 — 无崩溃, 布局随窗口自适应
- [x] 4. 最大化时边缘无缩放光标、拖不动
- [x] 5. 跟随态日志区: 最外 6px 被条带占用后, 区内滚轮/点击/文本选择照常
- [x] 6. 合并视图、双主题同流程
- [x] 7. 存量产品侧证 (不重打包; 由默认 false 保证)

**人工验收: 2026-12-14 用户实机「验收通过」(七条全过, patch 态构建)。**

## review 并账后复验项 (1 条)

- [x] 5b. **拖动可见竖拇指** (条带让位后, 拇指整体移出右缘 6px) —— 拖它应正常
  滚动而非触发窗口缩放 (review F1 修复的直接复验; 其余六条零触碰不回炉)

**复验: 2026-12-14 用户实机「验收通过」—— 五阶段 + 验收 (含 F1 复验) 全闭。**
