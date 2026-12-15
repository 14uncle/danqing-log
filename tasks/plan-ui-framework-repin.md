# Plan: UI 跟进·framework-repin

- @author 十四叔
- @date 2026/12/13
- spec：`docs/specs/SPEC-ui-framework-repin.md`（已批）
- 形态：单任务模块，顺序执行，零 commit（全绿后待用户点头单提 `Cargo.lock`）

## 任务序

### T0 前置检查（只读）

- `cat .cargo/config.toml` → 不存在 = patch 关着（存在则先 `rm` 再继续，path 态陷阱）。
- `git status --short` 记录无关改动清单（已知：CLAUDE.md / docs/intent/loglens-first-sale-30d-2026-11-17.md）；`stat -c '%y'` 对这两文件做 mtime 判活（并行会话教训）。
- `git ls-remote https://github.com/14uncle/danqing dev` 记录远端 HEAD sha（复钉目标）。

### T1 复钉 + diff 归因

- `cargo update -p danqing`。
- `git diff Cargo.lock` 逐行归因，预期形状只有三类：① danqing sha 行 ② windows/windows-core 0.61 族新增 ③ 上两者的可解释连带（如 windows 族的子依赖条目）。出现 wgpu / windows-sys 多版本并存等不可解释连带 → 停下查，不硬提交。
- 核对 lock 内 danqing sha = T0 记录的远端 HEAD。

### T2 验证（退出码直取，不接管道）

- `cargo test` 全量（以实测数为准对基线 521；测试**零修改**全绿才算零回归）。
- `cargo clippy --all-targets -- -D warnings` 零警告。
- `cargo fmt --check` 干净。
- 提交前再跑 `cargo build --locked` 复现验证。

### T3 记账回填

- 实测测试数 / sha / diff 归因结论写回 `tasks/todo-ui-framework-repin.md`。
- 人工冒烟四区（设置卡 / 弹层族 / 搜索过滤 / 导出对话框）记账待用户实机（`tools/run-log-dev.bat`）。

## 风险与对策（承 spec）

1. 框架行为真变化导致测试断言过期 → 停下逐条请裁，不静默改断言。
2. lock 出现不可解释连带 → 停下查（cargo-update-churn 教训）。
3. 并行会话共写 → 提交按路径只提 `Cargo.lock`；提交前复看 `git status` 首行与 mtime。
4. RustRover 并发 cargo 抢锁（Blocking waiting for file lock）→ 重跑即顺，不是配置问题。

## 阶段出口

- build 全绿 → review 阶段（家法五轴，对象 = lock diff + 验证记录）→ code-simplify 判不适用记档 → 用户点头后单笔提交 `Cargo.lock`（message 注明关联 capability-map）。
