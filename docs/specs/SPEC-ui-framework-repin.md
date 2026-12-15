# Spec: UI 跟进·framework-repin（模块 spec）— V1

- @author 十四叔
- @date 2026/12/13
- 状态：approved（2026-12-13 用户 go）；实现与验证记录见 `tasks/todo-ui-framework-repin.md`
- 上游：`docs/specs/capability-map.md`（UI 丰富化跟进 V1，已批准）模块 `framework-repin`
- 性质：**机械前置模块**——零产品代码改动，交付物只有 `Cargo.lock`（与验证记录）

## Objective

把 danqing git 依赖从 `7813d1d3`（2026-09-28）复钉到 dev 当日已推 HEAD（含 12-08「UI 丰富化」全批次 + 共 171 笔），**零回归**通过全量验证。这是后续六个采纳模块的前置：新 API（`IconKind`/`Button::icon`/`ContextMenu`/`EmptyState`/`SegmentedControl`/`push_soft_shadow`/`on_accent`）在复钉前根本不在依赖树里。

## 已核实事实（写进 spec 的都是查过的）

1. **GitHub 默认分支 = `dev`**（`gh api repos/14uncle/danqing`）→ 无 branch 的 git 依赖跟 dev，`cargo update -p danqing` 即到丰富化 HEAD，**不需要**改 Cargo.toml 加 `branch =`。
2. **danqing 依赖清单增量**（`git diff 7813d1d3..dev -- Cargo.toml`）：
   - 新 feature `self-update`（zip/sha2）——**可选**，本产品只开 `["update"]`，不拉入；
   - `windows-sys 0.59` 加两个 feature 位（同版本，不换 crate）；
   - **无条件新增** `windows 0.61` + `windows-core 0.61`（文件拖出壳层）→ 本产品 lock 将**新增条目，属预期形状**。
3. lock 现钉 `source = "git+https://github.com/14uncle/danqing#7813d1d3…"`（有 source 行，非 path 态）→ `cargo update -p danqing` 可直接命中。
4. 171 笔未见破坏性删除；但「弹层键盘通道」「焦点/hover 卫生」动过共用基建，零回归以测试+冒烟说话，不靠推断。
5. 工作树已有两处**无关**未提交改动（CLAUDE.md / `docs/intent/loglens-first-sale-30d-2026-11-17.md`，11-17 终止记落档）——必须与本模块提交隔离。

## Commands

```text
# 前置检查（纯字面命令）
cat .cargo/config.toml            # 应为「不存在」= patch 关着（若存在先 rm）
git -C ../danqing rev-parse dev   # 记录复钉目标 sha（应为已推 origin/dev 的提交）

# 复钉
cargo update -p danqing

# 验证三件套（退出码分开取，不用管道接 tail——假绿骗局家法）
cargo test > target/tmp-test.log 2>&1 ; echo "test exit: $?"
cargo clippy --all-targets -- -D warnings > target/tmp-clippy.log 2>&1 ; echo "clippy exit: $?"
cargo fmt --check

# 提交前复现验证（lock 提交后）
cargo build --locked
```

## 交付物

- `Cargo.lock`：danqing 行换新 sha + 可解释的新增条目（windows/windows-core 0.61 族）。
- 验证记录：三件套输出与实测测试数、复钉 sha、lock diff 逐行解释（写进模块 todo/验收记）。
- 人工冒烟记账（见 Success Criteria 末条）。

**不动**：`src/**`（零代码改动是本模块成立的判据）、`Cargo.toml`（事实 1 已排除改它的必要）、引擎仓、数据格式。

## Testing Strategy

- **全量测试 = 零回归判据**。基线记档 521（186 lib + 321 main + 11 genlog + 3 keygen，2026-10-07 实测）——**以本次实测数为准**，若与 521 不符先查明差异来源再定基线（老教训：别拿过期基线当回归尺）。
- 测试**零修改**通过才算零回归；若个别测试因框架行为真变化而判据过期 → **停下来逐条记账请裁**，不许静默改断言凑绿（家法）。
- clippy 0 警告 + fmt 干净。
- **lock diff 审查**：每一行变化归因到事实 2 的预期形状之一（danqing sha / windows 0.61 族 / 其可解释连带）；出现 wgpu、windows-sys 多版本并存等**不可解释连带** → 停下查，不硬提交（memory：cargo-update-churn 教训）。

## Success Criteria

1. `Cargo.lock` 钉 `danqing#<新 sha>`，且 `<新 sha>` = 执行时 `origin/dev` HEAD（记录在案）；`cargo build --locked` 通过。
2. 测试全绿**零修改**，实测数与基线一致（或差异已查明记账）；clippy 0；fmt 过。
3. lock diff 逐行可解释，形状 = 事实 2 预期。
4. 人工冒烟记账四区（map 风险 1）：设置卡开合/页签/主题、弹层族（显示列/字段查询/会话/导出格式）开关与 Esc、搜索/过滤走一遍、导出对话框开合——**无视觉破损、无卡死**。由用户实机（`tools/run-log-dev.bat` 启动），记 `tasks/todo-ui-framework-repin.md`。
5. 提交干净：按路径只提 `Cargo.lock`，不混入无关两文件（memory：并行会话混入教训）。

## Boundaries

- **Always**：三件套 + `--locked` 复现；lock diff 逐行归因；记录 sha 与实测测试数；冒烟四区记账。
- **Ask first**：要动 `Cargo.toml`；测试断言需要改（= 框架行为变化）；发现需框架侧修复（走联动链路：danqing 提交 push → 本仓再复钉，两仓分别提交注明关联）；diff 出现不可解释连带。
- **Never**：改 `src/**`；静默改测试凑绿；patch（`.cargo/config.toml`）开着时提交 lock（path 态陷阱）；提交混入无关文件。

## Out of Scope（本模块不做，留给后续模块）

- 六个采纳模块：`icon-adoption` / `interaction-states` / `visual-depth` / `empty-state` / `context-menus` / `theme-segmented`。
- `danqing-logfile` 复钉（本次不动它；若构建强制要求另行记账）。
- 版本号提升、发布链、商店动作。

## Open Questions

无（机械模块，不设开放问题）。Review 阶段照家法走 `/agent-skills:code-review-and-quality`，审查对象是 lock diff 与验证记录（零 src 改动）；code-simplify 判**不适用**并记档理由（无可简化代码）。

## 人工验收（2026-12-14 用户实机全过）

| # | 验收项 | 结果 |
|---|---|---|
| J1 | 设置卡开合 / 三页签 / 主题深浅切换 | ✅ |
| J2 | 弹层族四员（显示列 / 字段 / 会话 / 导出格式）开关与 Esc | ✅ |
| J3 | 搜索 / 过滤 / 清除 | ✅ |
| J4 | 导出对话框开合 / 取消 | ✅ |

判据：无视觉破损、无卡死。记账同步于 `tasks/acceptance-pending.md` J 组（2026-12-14）。
