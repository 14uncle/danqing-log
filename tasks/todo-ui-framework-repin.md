# Todo: UI 跟进·framework-repin

- @author 十四叔
- @date 2026/12/14
- spec：`docs/specs/SPEC-ui-framework-repin.md` ｜ plan：`tasks/plan-ui-framework-repin.md`

## 任务

- [x] T0 前置检查：`patch` 关（无 `.cargo/config.toml`）/ 无关两文件 mtime 停在 11-17 无活跃写入 / 远端 dev HEAD = `e96d9f7cfb29de6161340bdb414e90aac6fb00a9`
- [x] T1 外科复钉（见下「事故记」）
- [x] T2 隔离验证全绿（见下「验证记录」）
- [x] T3 归因与记账回填本文件

## T1 事故记（复发 2026-09-28 同型）

- **全量 `cargo update -p danqing` 与 `--precise e96d9f7c` 均触发 MSRV 感知重解析拨边**（同样的 32 行 diff）：13 条宽版本域 crate 的 windows 边线被重新拨到 0.61 族，`gpu-allocator 0.28`（→windows 0.61.3）与 `wgpu-hal 30`（→windows 0.62.2）跨版本类型错配，`wgpu-hal` 编不过（E0308/E0277 十条）。**与 2026-09-28 记档事故同型**：cargo update 连带重解撞 wgpu 的 windows 双版本错配。
- **疗法（成稿）**：回滚 lock 至 HEAD → 手编辑最小形 **3+/1−**：
  1. danqing sha `7813d1d3…` → `e96d9f7c…`（= 远端 dev HEAD）；
  2. danqing 依赖表 += `"windows 0.61.3"`、`"windows-core 0.61.2"`（两条边指向**既有**包条目，cargo 自身两次输出均给此位置）；
  3. **engine `danqing-encoding` 保持 `d86741ca` 不动**——新 danqing 对 encoding 仅 `pub use` re-export，未用新 API（grep 实证），拨边不必要、不夹带。
- 拨边零复发；`--precise` 拦不住重解析这一点已实证记档。

## 验证记录（以隔离树为准）

- 隔离 worktree = HEAD `c121763` + 外科 lock，`--manifest-path` 冷构建：
  - `cargo build --locked` ✅ 3m22s（wgpu 双版本在旧图下照常编译）
  - `cargo test --locked` ✅ **521 绿**（186 lib + 321 main + 11 genlog + 3 keygen），零失败，与记档基线**精确一致**
  - `cargo clippy --locked --all-targets -- -D warnings` ✅ 0 警告
  - `cargo fmt --check` ✅
- 主树合树跑得 533（= 521 + 12）：**并行会话 live-tail-follow 在途新增 12 条 `#[test]`（+12/−0，既有测试零删改）**，已归因；合树验证不作数，已按家法用隔离树终裁。
- 并行会话提交 **`d19372e`**（live-tail-follow + bottom-clamp，自称 548 绿）**未碰依赖/lock**；按新 HEAD 重起隔离 worktree 复验：
  - `cargo test --locked` ✅ **548 绿**（186 lib + 348 main + 11 genlog + 3 keygen = 521 + 27），零失败 —— 其 27 条新测试与复钉组合通过（不编码旧框架行为）。
  - ⚠ 期间踩两坑（均当场解，记档防复发）：① **并行会话开了本地 patch 模式**（`.cargo/config.toml`，danqing/logfile 指 farm 本地仓），cargo 运行把主树 lock **改写成 path 态**（config 自述风险实测发生）——提交前必须复看 `git diff --stat Cargo.lock` 并回写外科 lock；② 在 worktree 内 cwd 跑 cargo 会落 **MSVC 工具链**（09-13 教训复现，`link.exe` 报 extra operand）——`rustup override set --path <worktree> stable-x86_64-pc-windows-gnu` 解决。

## 待裁 / 后续

- **encoding 落后 2 笔待裁**：`dcc58cb` UTF-16 NUL 启发修复（零星 NUL 短文件误判转码吞行——真实缺陷修复，对 LogLens 有益）+ `573ad91` 新增 `decode_bytes`。本次按零回归原则不夹带；是否单独复钉请用户裁。
- 并行会话（live-tail-follow）正在共写 `src/`：提交只按路径提本模块 5 件，**src 七文件与 11-17 两文档不混入**。

## 人工验收（2026-12-14 用户实机全过）

- [x] 冒烟四区：设置卡开合/页签/主题
- [x] 冒烟四区：弹层族（显示列/字段查询/会话/导出格式）开关与 Esc
- [x] 冒烟四区：搜索/过滤走一遍
- [x] 冒烟四区：导出对话框开合
- 判据：无视觉破损、无卡死。（建议用 `tools/run-log-dev.bat` 启动）

## 阶段记账

- 实测测试数：**548 绿**（`d19372e` + 外科 lock 隔离树；`c121763` 时 521 与记档基线精确一致；主树合树 533 已归因）
- 复钉 sha：danqing `e96d9f7c`（远端 dev HEAD）；encoding 保持 `d86741ca`
- lock diff：**3+/1−** 外科最小形（1 sha + 2 新边）
- review 阶段：**已收口（2026-12-14，五轴）——APPROVE，零 Critical / 零 Required**。对象 = 本模块 5 件（Cargo.lock 3+/1− + 地图 + spec + plan + todo）。
  - FYI①「lock 手编辑」：与 skill 通例「never hand-edit」相反，但这是本仓成稿疗法（2026-09-28 记档事故同型）；且以隔离 worktree `--locked` 构建通过为证——cargo 接受该 lock 且不会再改写，可复现性成立。cargo 原生路径（全量 update / `--precise`）两次实证不可用（MSRV 拨边事故）。
  - FYI②「encoding 冻结」：lock 合法（`--locked` 验证），待裁项已记账，非缺陷。
  - 正确性补充：供应链面无新增——两条 windows 边的包条目（0.61.3 / 0.61.2）在旧 lock 中**已存在**（商店 COM 栈所用），本次仅加边；danqing sha = 远端 dev HEAD（`ls-remote` 互证）。
  - 遗留待办（非 review 缺陷）：spec 判据 #4 人工冒烟四区待用户实机；提交待用户点头。
- code-simplify：**判不适用**（零代码改动，无可简化面）
- 提交：**待用户点头**；单笔按路径 `git add Cargo.lock docs/specs/capability-map.md docs/specs/SPEC-ui-framework-repin.md tasks/plan-ui-framework-repin.md tasks/todo-ui-framework-repin.md tasks/acceptance-pending.md`
