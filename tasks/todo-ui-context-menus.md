# Todo: UI 跟进·context-menus

- @author 十四叔
- @date 2026/12/15
- spec：`docs/specs/SPEC-ui-context-menus.md` ｜ plan：`tasks/plan-ui-context-menus.md`

## 任务

- [x] T1 view.rs：`row_value()` 抽取（`selected_text` Row 臂搬家，两路同源）+ 复制值槽 `Rc<Cell<..>>` + `row_menus: [Node; 2]`（模式分双菜单：表格 复制行/复制单元格值/夹·去书签 + 分隔线；原始 两项）+ `children()` 双口露出（根派发全走 children 递归，键盘/点外收起零额外接线）+ 右键截流（`Msg::Select` 选中命中行/备值/放行菜单）+ hover 转发 + P29 注释清旧；验收修复补 `layout`/`sync` 转发（见下）
- [x] T2 main.rs 镜像臂 ×2：`Msg::ToggleBookmark`（`b` 键同路）+ `Msg::CopyToClipboard{source,text}`（`copy_text_verified` 写盘 + `copy_receipt` 同文案回执）
- [x] ~~T3 settings.rs：`merge_row_menu()` 单点包裹~~ —— **2026-12-15 验收裁去掉**（用户「去掉这个」）：`merge_source_rows()` 恢复裸行集，`merge_row_menu()` 与该锁删除
- [x] T4 新锁（验收后 7 条，含红线锁 2 首位）+ A/B 精确红 + 全量验证 **585 绿**（578 + 7）/ clippy 0 / fmt 过；**P29 旧锁就地改判** + 旧表头右键 D3 锁随验收裁改就地改判
- [x] T5 记账（验收 O 组入总清单 + 本文件；spec 实现记 7 条，人工验收节待实机后回填）

## 验收首跑回归修复 (2026-12-15 首轮, 用户实机报「打开 .jsonl 和 .log, 右键菜单都出不来」)

- 现象: 表格/原始两模式行右键均无菜单。
- **Prove-It 复现锁先行**: 几何复归锁修复前精确红 —— 右键后 `popup_area()` 为 `Rect { origin: (300, 4), size: 0×0 }` (旧锁只断言 `is_some()`, 零尺寸照样 Some → 5 条旧锁全绿而实机不可见)。
- 根因: LogView 内部宿主的字段子节点 `row_menus` 未接 `sync`/`layout` —— `children()` 露出只喂根派发 (`paint_popups`/`dispatch_popup_*`), 菜单宽/条目行几何只在 `ContextMenu::layout` 里算; 缺席则 `menu_size` 恒 0 / `rows` 空 = 屏上画不出来且条目点不中。暗色主题同样不流动 (`bind_theme` 已挂但 `LogView::sync` 未转发)。
- 修复: `LogView::layout` 布局两菜单 (`Constraints::loose(constraints.max())`); `LogView::sync` 转发两菜单 sync; `row_menu` 补 `.bind_theme(|app: &LogApp| app.theme.theme())`。
- 复归锁 ×2 (均修复前精确红): 几何 + 首条「复制行」可点命中; 双主题暗色底。

## 验收反馈三条处理 (2026-12-15 二轮)

1. **合并源卡行右键去掉** → B 撤（`settings.rs` 回裸 `merge_source_rows()`，镜像锁删）。
2. **表头右键入口去掉**（用户确认「去掉表头右键入口」；列管理只留「列…」按钮）→ 删 `LogView::event` 表头右键分支；旧 `header_right_click_opens_col_menu` 改判 `header_right_click_opens_nothing_and_cols_button_is_sole_entry`，本模块红线锁改 `header_right_click_opens_no_menu`（表头右键零消息、零菜单、Ignored）。
3. **菜单展开期 hover 串行**（「右键菜单鼠标移动，hover 同时命中了表格行」）→ `LogView::event` 菜单开着时转发菜单 hover 后清空自身全部 hover 缓存并短路（不再按屏下坐标算 `hover_row`）；锁 `open_row_menu_suppresses_underlying_row_hover`（A/B 摘短路精确红 `hover_row=3`）。
4. 最终三件套: **585 绿**（186 lib + 385 main + 11 genlog + 3 keygen）/ clippy 0 / fmt 过。

## 新锁与 A/B 记录

| 锁 | 抓什么 | A/B |
|---|---|---|
| `header_right_click_opens_no_menu`（红线·验收裁改） | 表头右键零消息、零行菜单、`Ignored`（表头右键入口已去掉） | 恢复旧分支即红 |
| `header_right_click_opens_nothing_and_cols_button_is_sole_entry`（验收裁改） | 表头右键/中键不开列管理；「列…」按钮左键仍独发 `OpenColMenu`；行区右键不开列管理 | 旧 D3 锁就地改判 |
| `right_click_does_not_disturb_left_gestures`（红线） | 右键恰产 Select + 菜单开、不造文本选区、事后左键照常 | 摘菜单放行 **精确红**（「行区右键须弹出菜单」） |
| `row_menu_copy_items_carry_same_values` | 备值 == `row_value()`/`cell_value()` 原产物逐字节（Row/Cell 双腿）+ 条目随信同产物 | 备值换手搓 **精确红** |
| `row_menu_bookmark_targets_right_clicked_row` | 目标 = 右键行（Select 先行）+ 既有 `Msg::ToggleBookmark` | 换 Msg **精确红** |
| `row_menu_popup_has_geometry_and_is_clickable_after_log_view_layout`（验收首跑修复） | 布局后弹层真实尺寸 > 0 且首条可点命中 | 摘 `LogView::layout` 菜单布局 **精确红**（`Rect size 0×0`） |
| `row_menu_follows_app_theme`（验收首跑修复） | 暗色主题下弹层底 = 暗色 background | 摘 sync 转发或 bind_theme **精确红**（仍浅色底） |
| `open_row_menu_suppresses_underlying_row_hover`（验收二轮修复） | 菜单展开期 CursorMoved 不得点亮底层表格行 hover；菜单自身 hover/Enter 仍生效 | 摘短路 **精确红**（`hover_row=3`） |
| ~~`merge_row_menu_mirrors_remove_button`~~ | —（B 于 2026-12-15 验收裁去掉，锁一并删除） | — |

## 人工验收（2026-12-15 用户实机，双主题）—— ✅ 全过

- [x] O1 表格模式行右键：菜单光标锚点、三目+分隔线、复制行/复制单元格值内容对（含展开子行/滚出视口格）、夹书签生效（菜单展开期底层行 hover 不亮）
- [x] O2 原始模式行右键两项（无「复制单元格值」）；表格模式行号槽/展开区右键点「复制单元格值」= 行兜底
- [x] O3 表头右键无动作（入口 2026-12-15 裁去掉，列管理只「列…」按钮）；行区右键不触左键手势（双击选词/框选/列宽手柄）
- [x] ~~O4 合并源卡行右键~~ 已撤（2026-12-15 用户裁去掉）
- [x] O5 菜单键盘导航（↑↓/Enter/Esc）+ 点外收起 + hover 高亮/禁用压淡（硬规则）
- [x] O6 双主题：菜单底不透、shadow_md 投影、遮叠正确

## 阶段记账

- 实测测试数：**585 绿**（186 lib + 385 main + 11 genlog + 3 keygen；基线 578 + 7 新锁，merge 镜像锁随 B 撤销）。clippy 0 / fmt 过。改动面 = `view.rs` + `main.rs`（2 条镜像臂，PickLogFile 同款先例）+ 文档族（`settings.rs` 已随 B 撤净）。
- review：**APPROVE，零 Critical / 零 Required**（五轴，2026-12-15）。FYI×2 记档：P29 旧锁就地改判保全中键/⚙/左键对照（判据注记在档）；表头右键双锁并存（旧 = D3 原锁，新 = 红线含「行菜单不弹」）→ 验收裁改后两锁一并改判（header 开任何菜单/产任何消息即红）。
- code-simplify：`row_value()` 抽取 = Ctrl+C 与菜单两路共用同一构造点（顺手收口）；死辅助 `menu_press` 随手删；其余判不动。判收口。
- 提交：**用户 2026-12-15「go」授权**。按路径 6 件（`view.rs`/`main.rs` + SPEC/plan/todo + acceptance O 组；`settings.rs` 已净不入列）。`Cargo.lock` 零改动。**共写文件纪律**：view.rs/main.rs 按路径 add + push 前无 patch worktree `--locked` 复验。
