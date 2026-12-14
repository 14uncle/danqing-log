# Plan: UI 跟进·interaction-states

- @author 十四叔
- @date 2026/12/14
- spec：`docs/specs/SPEC-ui-interaction-states.md`（已批准）
- 性质：纯状态接线——只动 `settings.rs` + 文档；零布局改动、零 main.rs/view.rs 触碰

## 关键设计：可测单点抽取（返回 `Button` 具体型）

状态断言走 `Widget::sync(&app)` + `Button::is_loading()/is_disabled()`（与框架锁同手法），
前提是绑定烘在**具名单点函数**里（`settings_tabs` 先例）。`format_btn` 返回型
`impl Widget` → `Button`（调用点可链绑定；6 个无绑定调用点零改动）。

| 单点函数 | 烘入绑定 | 调用点 |
|---|---|---|
| `purchase_btn() -> Button` | `bind_loading(purchase_in_flight)` | 许可页 + 升级对话框（**两份「购买中…」Text::bind 同形块随抽取消解**，清旧文字） |
| `activate_btn() -> Button` | `bind_disabled(purchase_in_flight)` | 许可页 |
| `deactivate_btn() -> Button` | `bind_disabled(purchase_in_flight)` | 升级对话框 |
| `export_format_btn(pick, label) -> Button` | `bind_disabled(export_job.is_running())` | 导出格式菜单 ×3 |
| `merge_action_btn(icon, label, msg) -> Button` | `bind_disabled(merge_job_live)` | 合并源弹层 加源…/移除 |

不抽取不动：「退出合并」toggle（无窗可绑）、恢复默认/删除（同步瞬时）、过滤提交/搜索（Q1 defer）、
导出…（双用取消钮，B1）。

## 任务分解

- **T1** `format_btn` 返回 `Button`；`purchase_btn` 抽取 + A1 接线（删两份「购买中…」切换与「至少文案不撒谎」注释）；`activate_btn`/`deactivate_btn` 抽取 + A2 接线。
- **T2** `export_format_btn` 抽取 + A3 接线（export_menu_card ×3 换用）；`merge_action_btn` 抽取 + A4 接线（merge_actions_row ×2 换用）。
- **T3** 新锁 5 条 + A/B + 全量验证（基线 563，+5 预期 568）/ clippy 0 / fmt 过。
- **T4** 记账：验收 L 组入总清单 + spec 回填节 + 本账。

## 计划核实（事实，非估计）

1. **`purchase_in_flight`/`export_job`/`merge_job_live` 根模块私有字段，settings 是根子模块可直接读写**——既有 `Text::bind` 已消费 `purchase_in_flight`，接线与测试赋值均零可见性改动。
2. **`ExportJob::running` 由 `launch` 同步置 true、只在 `poll`/`invalidate` 复位**——测试「导出在途」用 launch 临时小文件 + **不 poll** = 确定性在途，无竞态（不赌 worker 线程）。fixture 照 export.rs 测试同款（临时文件 + `LogFile::open` + `Arc`）。
3. **`Button::loading` 隐字隐图标只留脉冲**（框架锁 `loading_paints_loading_icon_and_hides_child`）；加载收起对齐 = 绑定闭包与状态源同生共死，`purchase_in_flight` 置/清点已配对（`app_license.rs` 成功 + 失败 :71 都清）。
4. **`loading_color` 静态默认 WHITE**（spec Q2 裁接受）：产品钮底全为 accent 深青，白脉冲过 AA，不设 `loading_color`。
5. 测试构造夹具 `LogApp::new_empty()` / `new_empty_at(cfg)` 既有；主题双态断言手法照 `accent_labels_use_on_accent_ink` 先例。

## 新锁设计（5 条，均 A/B 摘绑定精确红）

| 锁 | 断言 | A/B |
|---|---|---|
| `purchase_button_shows_loading_while_purchase_in_flight` | `purchase_btn().sync(app)` 后 `is_loading()`；两态对照 | 摘 `bind_loading` 红 |
| `license_actions_disabled_while_purchase_in_flight` | 激活/去激活在途 `is_disabled()`、平时可点 | 摘 `bind_disabled` 红 |
| `export_format_buttons_disabled_while_export_running` | launch 不 poll → 三钮 `is_disabled()` | 摘 `bind_disabled` 红 |
| `merge_actions_disabled_while_merge_job_live` | `merge_job_live = true` → 加源/移除 `is_disabled()` | 摘 `bind_disabled` 红 |
| `loading_and_disabled_clear_with_state` | 状态源复位 → 非 loading 非 disabled（防卡死） | — |

## 风险与边界

- 框架 `Button` 具体型公开（`danqing::widget::Button` 已导入 settings.rs），返回 `Button` 无封装缺口。
- 布局零变化：disabled 是绘制层、loading 隐子项按 `loading_icon_size` 画脉冲（近似原 icon 宽）——既有宽守卫（`license_buttons_row_fits_card_width` 等）必须照绿；越界只收 padding 不删守卫。
- 并行会话隔离：本模块零 main.rs/view.rs 改动（设计目标，非事后补救）。
