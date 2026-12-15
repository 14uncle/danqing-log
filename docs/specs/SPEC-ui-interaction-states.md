# Spec: UI 跟进·interaction-states（模块 spec）— V1

- @author 十四叔
- @date 2026/12/14
- 状态：proposed（待用户批准）
- 上游：`docs/specs/capability-map.md`（UI 丰富化跟进 V1，已批准）模块 `interaction-states`
- 性质：**纯状态接线模块**——零新功能、零布局改动；把五个在途窗口的禁用/加载反馈统一到框架交互态契约（`bind_loading` / `bind_disabled`），拆掉手搓的「XXX中…」文案切换

## Objective

复钉后框架 `Button` 已带完整的禁用/加载态契约（压淡、脉冲、事件拦截、焦点跳过），产品侧 `bind_loading`/`bind_disabled` **至今零接线**——在途反馈全靠各处手搓文案切换（「购买中…」Text::bind、「取消导出 N%」标签切换）。本模块把能力地图点名的五个在途窗口（导出中 / 过滤·搜索 job / 打开索引中 / 购买·激活中 / 更新检查中）逐个落到框架共享辅助上，「不各写一套」。

## 已核实事实（侦察所得）

1. **框架契约**（`danqing/src/widget/base/button.rs` + `widget/state.rs`，均为共享辅助）：
   - `bind_loading`：加载态隐藏 icon+label 只留脉冲 Loading 图标（`loading_paints_loading_icon_and_hides_child` 框架锁在案），拦截输入、跳过焦点（`is_clickable = !(disabled || loading)`）；`loading_alpha` 随 `LOADING_PERIOD` 1.2s 脉动。
   - `bind_disabled`：标签/图标压淡（`DISABLED_ALPHA` 0.45）+ `disabled_scrim` 铺底（可 `bind_disabled_scrim` 跟主题）；同样拦截输入、跳过焦点。
   - **`loading_color` 只有静态值、无 `bind_` 变体**（默认 `Color::WHITE`）——脉冲色不能跟 `on_accent`。
   - `TextInput` / `Switch` / `Tabs` **无** disabled/loading API；`state.rs` 的绘制辅助是 `pub(crate)`，产品自绘件够不着。
2. **产品在途窗口盘点**（LogApp 11 个异步 job，地图点名五窗）：

| 窗口 | 状态源 | 触发 UI | 现状反馈 |
|---|---|---|---|
| 购买中 | `purchase_in_flight: bool`（`app_license.rs` 防重入闸置/清） | 「获取付费层」×2（许可页 + 升级对话框，框架 Button） | **手搓 Text::bind 文案切换**「购买中…」；代码注释自嘲「按钮藏不了——至少文案不撒谎」 |
| 激活/去激活 | 同上（互斥窗） | 「激活」「已有 key？去激活」（框架 Button） | 无在途防护；激活本体**同步瞬时**（Ed25519 离线验 + 落盘），真正异步的是购买 |
| 导出中 | `export_job.is_running()`（可达 ~20s：pretty 18.1s / CSV 20.7s 实测） | 格式三钮（原始行/JSON 美化/CSV，框架 Button）；底栏「导出…」为**自绘** | 格式钮无在途态，重触发靠事后 Warn「已有导出进行中」；底栏钮标签切换「导出…」↔「取消导出 N%」（SPEC-v1x-export D7 双用设计，兼取消） |
| 过滤/搜索 job | `filter_pending` / `filter_job` / `search_job` | 「过滤」提交钮 = **自绘** `SubmitInput` 复合件；搜索 = TextInput Enter | 在途无显式指示（`app_status.rs:61` 仅抑制部分状态刷新）；实测快路径 **40–120ms/1GB**（PERFORMANCE_REPORT） |
| 打开索引中 | `open_job` | 无按钮（Ctrl+O / 启动 / 轮转重建） | **已是加载态本体**：空态分支画 Loading 占位双行 + OpenPhase 阶段感知进度（2026-09-12「数字与视觉不符」教训的既定修法） |
| 更新检查中 | `app_update` 后台线程（GitHub 轨启动一次 / 商店轨缓存闸） | 无用户触发钮 | **静默即既定设计**（隐私政策「唯一的联网动作」口径）；结果以更新角标/版本行动作钮呈现 |
| 合并重建 | `merge_job_live: bool`（T7 手搓 in-flight 标记） | 「加源…」「移除」（框架 Button） | 无在途态；AsyncJob 代次语义拒旧轮（不炸），但可叠加触发 |

3. **字段可见性**：`purchase_in_flight` / `export_job` / `merge_job_live` 是根模块私有字段，settings.rs 是根的子模块——**可直接读**（既有 `Text::bind` 已在消费 `purchase_in_flight`），接线零可见性改动、零 main.rs 触碰。
4. **AsyncJob 代次契约**（跨模块红线）：`invalidate()` 作废在途轮、`poll` 只拾最新代——加载态必须与代次对齐，作业结束/作废即收起，不得卡死（`purchase_in_flight` 的置/清点已配对，`app_license.rs:71` 失败路径也清）。

## 采纳清单

### A. 框架 Button 接线（共享辅助直用，替换手搓）

| # | 点位 | 接线 | 说明 |
|---|---|---|---|
| A1 | 「获取付费层」×2（许可页 + 升级对话框） | `.bind_loading(\|app\| app.purchase_in_flight)` | **删**「购买中…」Text::bind 文案切换与「至少文案不撒谎」注释（清旧文字）；加载时框架隐字隐图标只留脉冲 |
| A2 | 「激活」「已有 key？去激活」 | `.bind_disabled(\|app\| app.purchase_in_flight)` | 许可操作互斥：购买在途禁激活/去激活（防并发许可写）；disabled 自带事件拦截 + 焦点跳过 |
| A3 | 格式三钮（原始行/JSON 美化/CSV） | `.bind_disabled(\|app\| app.export_job.is_running())` | 导出在途重开格式菜单 = 压淡不可点（20s 级窗口的可见反馈）；「已有导出进行中」Warn 保留作后手 |
| A4 | 「加源…」「移除」 | `.bind_disabled(\|app\| app.merge_job_live)` | 合并重建在途（1s 级）禁再触发；代次语义仍兜底，此为可见反馈 |

### B. 非框架钮 / 无钮窗口（记档不接线，附理由——家法「不硬凑」）

| # | 窗口 | 裁法 | 理由 |
|---|---|---|---|
| B1 | 导出…（自绘，兼取消） | **不动** | 「取消导出 N%」双用标签是 SPEC-v1x-export D7 既定设计（同一按钮 = 取消）；换成脉冲会吞掉取消语义 |
| B2 | 过滤/搜索（自绘 SubmitInput / TextInput） | **本轮不接**，见 Open Q1 | 实测 40–120ms 快路径，加载态即闪帧噪音；自绘钮要接脉冲须先立框架 delta（`state::paint_loading` 公开），与 icon-adoption Q1 同族另议 |
| B3 | 打开索引（无钮） | **不重复接线** | 阶段感知进度 + 空态 Loading 占位已是加载态本体（2026-09-12 既定修法） |
| B4 | 更新检查（无钮、静默） | **不接线** | 启动后台静默检查是隐私政策口径的既定设计；加「检查中…」是为 100ms 级缓存闸制造噪音 |
| B5 | 「会话」「列…」弹层钮（恢复默认/删除） | **不接线** | 无在途窗口（同步瞬时）；无状态可绑就不绑（不硬凑） |
| B6 | 「移除」D 闸（两源拒删指路） | **保持现状** | 闸的反馈是指路 Warn（交互反馈已满足）；改成 disabled 会吞掉指路文案——2026-09-29 用户裁定的行为不动 |

### C. 加载收起对齐（跨模块契约落锁）

- A1 的 loading 与 `purchase_in_flight` 同生共死：置 true 即脉冲、置 false（成功 `app_license.rs` / 失败 :71）即收——**加载态不得早退或滞留**。
- A3/A4 同理跟 `is_running()` / `merge_job_live` 的置清点。

## Testing Strategy

- **新锁（≥4）**：
  1. `purchase_buttons_show_loading_while_purchase_in_flight` —— `purchase_in_flight = true` 时两枚「获取付费层」`is_loading()` 且标签被隐（A/B：摘 `bind_loading` 精确红）；
  2. `license_actions_are_disabled_while_purchase_in_flight` —— 购买在途「激活」「去激活」`is_disabled()`（A/B：摘 `bind_disabled` 精确红）；
  3. `export_format_buttons_are_disabled_while_export_running` —— 导出在途三钮 `is_disabled()`；
  4. `loading_clears_when_purchase_in_flight_clears` —— 收起对齐（防卡死锁：false → 非 loading）；
  5. （可选）`merge_actions_disabled_while_merge_job_live`。
- **布局守卫复跑**：disabled/loading 是绘制层 + 子项隐藏，图标布局宽不变（脉冲按 `loading_icon_size` 画）——既有宽守卫（`license_buttons_row_fits_card_width` 等）必须全绿；越界不许删守卫。
- 基线 **563 绿**（2026-12-14 实测，含 icon-adoption 5 锁），测试断言不得为凑绿而松弛。
- 双主题人工验收（L 组，记 `tasks/acceptance-pending.md`）。

## Success Criteria

1. A1–A4 落地；B1–B6 记档点位与理由入档（本 spec 即档）。
2. 「购买中…」手搓文案切换清零（含旧注释）；产品侧 `bind_loading`/`bind_disabled` 零接线 → 清单点位全覆盖。
3. 新锁 ≥4，全量 ≥563 绿、clippy 0、fmt 过。
4. 人工验收（双主题）：脉冲对位不跳版、压淡可辨、hover/禁用反馈不丢（2026-12-07 硬规则）、购买结束/失败加载必收（不卡死）。
5. 并行会话隔离：只动 `settings.rs` 与新增文档（plan/todo/SPEC）+ `tasks/acceptance-pending.md`；`view.rs`/`main.rs` 不碰（事实核实：零可见性改动即可接线）。

## Boundaries

- **Always**：加载态与 AsyncJob 代次对齐（结束/作废必收起）；每个改动元素过交互反馈硬规则；换表现顺手清旧文字（「购买中…」注释）；机器锁 + 双主题实机验收。
- **Ask first**：要动框架（公开 loading 画法 / `loading_color` 绑定）；要碰 `view.rs`/`main.rs`；要动 `SubmitInput` 复合件。
- **Never**：自绘第二套禁用色/加载动画（不各写一套）；吞掉「取消导出」双用语义；为同步瞬时操作造 loading；静默跳过守卫。

## Out of Scope（Deferred）

- 过滤/搜索在途加载态（Open Q1 的框架 delta 路径，与 icon-adoption Q1 自绘钮图标化同族，另立 mini-delta 一起议）。
- `loading_color` 跟 `on_accent` 绑定（Open Q2）。
- 下一模块 `visual-depth`；版本号/发布链。

## 人工验收（2026-12-14 用户实机，双主题）—— ✅ 全过

清单原文 = `tasks/acceptance-pending.md` L 组（L1 许可页购买加载+互斥 / L2 升级对话框同款 / L3 导出在途格式钮 / L4 加载收起 / L5 hover·禁用反馈），五条一次全过，零缺陷回填。落地与 spec 零分叉（新锁 5 条 = 计划数）。

## Open Questions

| # | 问题 | 建议 |
|---|---|---|
| Q1 | 过滤/搜索在途要不要加载态？自绘触发钮够不着框架脉冲 | **本轮不接**（40–120ms 快路径 + 需跨仓 delta）；真要做连同 icon-adoption Q1 立「自绘件共享绘制辅助公开化」mini-delta |
| Q2 | `loading_color` 静态默认 WHITE，在亮 accent 底上脉冲对比弱 | **接受记档**（产品钮底全为 accent 深青 `#0F766E`，白脉冲过 AA；真撞亮 accent 再议 delta） |
| Q3 | 打开索引中 / 更新检查中两个地图命名点位无框架钮触点，B3/B4 记档不接线是否成立？ | **成立**（打开 = 阶段进度 + Loading 占位即加载态本体；更新 = 静默检查既定设计） |
