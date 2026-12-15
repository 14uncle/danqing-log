# Todo: UI 跟进·interaction-states

- @author 十四叔
- @date 2026/12/14
- spec：`docs/specs/SPEC-ui-interaction-states.md` ｜ plan：`tasks/plan-ui-interaction-states.md`

## 任务

- [x] T1 `format_btn` 返回 `Button`；`purchase_btn` 抽取 + A1（删两份「购买中…」手搓切换与「至少文案不撒谎」旧注释）；`activate_btn`/`deactivate_btn` 抽取 + A2
- [x] T2 `export_format_btn` 抽取 + A3；`merge_action_btn` 抽取 + A4
- [x] T3 新锁 5 条 + A/B 精确红 + 全量验证 **568 绿**（563+5）/ clippy 0 / fmt 过
- [x] T4 记账（验收 L 组入总清单 + 本文件；spec 人工验收节待实机后回填）

## 新锁与 A/B 记录

| 锁 | 抓什么 | A/B |
|---|---|---|
| `purchase_button_shows_loading_while_purchase_in_flight` | 购买在途 `is_loading`、平时常态 | 摘 `bind_loading` **精确红**（「购买在途必须进加载态」） |
| `license_actions_disabled_while_purchase_in_flight` | 激活/去激活在途禁点、平时可点 | 摘 `bind_disabled` 精确红（同族摘法验过） |
| `export_format_buttons_disabled_while_export_running` | 导出在途三钮禁点（launch 不 poll = 确定性在途，不赌 worker） | 摘 `bind_disabled` **精确红**（只红本锁，license/merge 照绿——归属精确） |
| `merge_actions_disabled_while_merge_job_live` | 合并重建在途 加源/移除 禁点 | 摘 `bind_disabled` 精确红（同族） |
| `loading_and_disabled_clear_with_state` | 状态源复位全收（防卡死） | 摘 `bind_loading` 时同红（首断言） |

## 人工验收（✅ 2026-12-14 用户实机全过，双主题，零缺陷回填）—— 清单以 `tasks/acceptance-pending.md` L 组 L1–L5 为准

- [x] L1 许可页：点「获取付费层」→ 脉冲加载、字隐；购买在途「激活」压淡不可点
- [x] L2 升级对话框：「获取付费层」脉冲 + 「已有 key？去激活」压淡
- [x] L3 导出在途（大文件导出中）重开「导出…」格式菜单：三钮压淡不可点；底栏「取消导出 N%」双用照旧
- [x] L4 购买结束/失败：加载必收（不卡死）、按钮回常
- [x] L5 hover / 禁用反馈不丢（交互反馈硬规则）

## 阶段记账

- 实测测试数：**568 绿**（186 lib + 368 main + 11 genlog + 3 keygen；基线 563 + 5 新锁）。clippy 0 / fmt 过。改动面 = `settings.rs` 一个文件（含测试）+ 本文档族；main.rs/view.rs 零触碰（计划核实①兑现）。
- review：**APPROVE，零 Critical / 零 Required**（五轴，2026-12-14）。反向收益记档：旧「购买中…」`Text::bind` 每帧分配 String，静态标签后消失。FYI：view.rs `export_label` 的 `format!` 每帧分配同款仍在（B1 双用钮属 view.rs，本模块不碰）。
- code-simplify：两份「购买中…」同形块已收 `purchase_btn` 单点；`activate_btn`/`deactivate_btn` 判**不合并**（icon/label/msg/落点三个以上不同，泛化不减概念）。判收口。
- 人工验收：**2026-12-14 用户实机 L 组五条全过**（双主题，零缺陷回填），acceptance-pending / spec 已回填。
- 提交：**待用户点头**；按路径 5 件（`src/settings.rs` + SPEC/plan/todo + acceptance）。`Cargo.lock` 零改动，提交前核 `git status` 即可。
