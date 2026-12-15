# todo-live-tail-follow: 实时追新自动钉底 — 任务单

> 作者: 十四叔 · 日期: 2026-12-13 · 依据: `tasks/plan-live-tail-follow.md`
> 每任务单会话可完成; 顺序 = 依赖序; 每条带验收 + 验证; 涉及文件 ≤5。

- [x] T0: 短文件落底形态探针 (可与 T1 并行)
  - Acceptance: paint 级测试真画一遍 10 行文件 `top=count−1`, 断言行字形位置, 结论
    (是否「末行顶第一行+留白」) 落 spec 实现记; **只记录不动手**。
  - Verify: 新测试绿; spec 实现记有结论句。
  - Files: `src/tests.rs` 或 `src/view.rs` 测试区, `docs/specs/SPEC-live-tail-follow.md`

- [x] T1: follow 路由访问器 + `at_bottom_now` 谓词 + 合并缺口修复 (spec D4②③)
  (执行记: 谓词 `at_bottom_now` 挪 T3 与其消费点同批 —— T1 只路由, 免 dead_code
  防腐剂; D4① 入口默认钉尾同批落 `apply_merge_outcome`, 改判 5 支测试已注明)
  - Acceptance: `cur_follow`/`set_follow` 按工作区路由; 现有脱钉点 (main.rs:1312/1324)、
    End (1348)、toggle (1009)、追加钉底 (app_open.rs:372) 全走访问器; **合并滚动脱钉、
    合并态 End 不再串单文件 flag**。
  - Verify: 新锁 `merge_scroll_unfollows_merge_follow_only` +
    `goto_end_in_merge_does_not_touch_single_follow` (A/B 摘路由精确红); 三件套绿。
  - Files: `src/main.rs` / `src/app_open.rs` / `src/tests.rs`

- [x] T2: D1-A 打开落底默认钉底
  - Acceptance: `apply_fresh` = 落底 (`set_top(max_top())`) + 选末行 + `set_follow(true)`;
    既有落点断言改判清单逐条注明 (先盘点 grep 再动手, 超 5 条停下回报)。
  - Verify: 新锁 `fresh_open_lands_at_bottom_and_follows` (A/B 摘默认跟精确红); 三件套绿。
  - Files: `src/app_open.rs` / `src/tests.rs`

- [x] T3: D2 全路径迁移 (plan §2 审计表 #1-4, #7-14 逐点)
  - Acceptance: 13 调用点全部归类迁移 (审计表打勾随 commit); 新锁族: 滚轮回底重钉 /
    滚动条拖底重钉 / 搜索跳中部脱钉且追加不拽 / GotoStart 脱钉 / 过滤重建脱钉 /
    rebuild 在跟钉底保持 / 谓词 2×2 边界; 追加钉底与 `pin_tail` 不 sync 不变。
  - Verify: 每条新锁 A/B 红在案; follow 锁族全量 (新旧 ≥12) 绿; 三件套绿。
  - Files: `src/main.rs` / `src/app_filter.rs` / `src/app_open.rs` / `src/app_persist.rs`
    / `src/tests.rs`

- [x] T4: 收尾对账
  - Acceptance: 每个 `set_follow` 路径不漏 `refresh_status` (状态栏「· FOLLOW /
    · 跟随」随动, 交互反馈硬规则); 基线对账 521+N−M(改判逐条列); 无 patch
    `--locked` 构建过且 lock 零变化; spec 实现记回填 (T0 结论 / 收口形 / 过滤语义)。
  - Verify: `cargo fmt` + `cargo clippy --all-targets -- -D warnings` + `cargo test`
    全绿; 对账表进 spec 实现记。
  - Files: `docs/specs/SPEC-live-tail-follow.md` / `src/tests.rs`

---

## 人工验收单 (机器全绿后交用户实机; spec §6 原文九条)

> **全套操作手册**: `docs/acceptance-runbook.md` (§3 分步: A 组跟随 / C 组合并 / D 组轮转)。

> 喂料工具: `python tools/logfeed.py <文件>` (或把文件拖到 `tools/logfeed.bat`) ——
> 默认 250ms 一行、级别混入 (直方图/级别过滤可跟); `--rotate-every N` 验轮转 (第 8 条);
> `--format jsonl` 验表格模式跟随; `--interval/--lines/--count` 控节奏与总量。

- [x] 1. 脚本持续追加日志, 打开零操作 —— 视口钉最新, 状态栏 FOLLOW 在
- [x] 2. 上滚翻 100 行 —— 不被拽走; 回底部 —— 自动恢复跟随
- [x] 3. 搜索跳中部命中 + 继续追加 —— 停在命中处
- [x] 4. `f` 关/开、End 跳底 —— 与现状一致
- [x] 5. 合并活日志多源 —— 新事件钉尾, 上滚脱钉, 回底重钉
- [x] 6. 双主题状态栏 FOLLOW 字样可辨
- [x] 7. 过滤后滚到底部 —— 恢复过滤结果实时追新
- [x] 8. 活日志轮转 —— 在跟则继续钉底不断跟
- [x] 9. 短文件 (< 一屏) 打开落底观感 —— 判是否触发「贴底钳制」另立 spec
       (触发器已兑现: SPEC-bottom-clamp 已实现并随本批验收通过)

**人工验收: 2026-12-14 用户实机「验收通过」(九条全过; 步骤与素材见 `docs/acceptance-runbook.md`)。**
