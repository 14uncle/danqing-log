# Plan: UI 跟进·context-menus

- @author 十四叔
- @date 2026/12/15
- spec：`docs/specs/SPEC-ui-context-menus.md`（已批准，Q1「夹 / 去书签」/ Q2 模式分双菜单 / Q3 已撤（B 验收裁去掉）/ Q4 不挂快捷键列）
- 性质：纯入口；动 `view.rs`（行菜单宿主）+ `main.rs`（2 条镜像臂）+ 文档（`settings.rs` 原 B 合并菜单于 2026-12-15 验收裁去掉、已净）

## 关键设计

1. **行菜单 = LogView 内部宿主**（`row_menus: [Node; 2]`，表格/原始各一）：
   - **`children()` 露出两菜单** → 框架 `paint_popups`/`dispatch_popup_event`/`dispatch_popup_key`/`dismiss_popup_at` 全部走 `children()` 递归（mod.rs:282-300 实证），键盘导航/点外收起/浮层绘制**零额外接线**；
   - 右键截流：LogView::event 接行区右键——先选中命中行（镜像左键点选指针，文本选区不触）→ 备好复制值 → 把右键事件**放给菜单**（`menu.event(event, 行区, msgs)`，ContextMenu 自己 `open_at` 光标）；
   - **表头右键不经菜单**：原红线「表头右键照旧开列管理（D3）」于 **2026-12-15 验收裁改为去掉表头右键入口**（列管理只留「列…」按钮），表头右键零消息零菜单 `Ignored`。
2. **复制值随信**（分发路径定案）：弹层内鼠标按下经 `dispatch_popup_event` **直达菜单节点、app 队列直送**（「命中即拥有」，本地队列拦截不可行）→ 右键时 LogView 用**既有构造点**（`selected_text` 的 Row 臂抽出 `row_value()` 方法 + 既有 `cell_value()`）算好值存 `Rc<Cell<Option<String>>>`（与条目闭包共享），条目点击 → `Msg::CopyToClipboard { source, text }` → main.rs 臂写剪贴板 + `copy_receipt` 回执（构造点零搬家，`sub_row_text`/`cell_value` 唯一性保持）。
3. **~~合并行菜单 = 树上包裹~~**（2026-12-15 验收裁去掉 B）：`merge_source_rows()` 恢复裸行集。
4. **v1 边界**：合并**视图**行右键不出菜单（其复制=源文件切片、书签=merge bundle 特殊语义，另议）——行菜单仅单文件表格/原始双模式。

## 任务分解

- **T1** view.rs：`row_value()` 抽取（selected_text Row 臂搬家，行为零变化）+ `copy_row_slot`/`copy_cell_slot`（`Rc<Cell<Option<String>>>`）+ `row_menus: [Node; 2]` 构造（条目：复制行/复制单元格值/夹·去书签 + 分隔线；图标 Copy/Trash?/Bookmark 待盘点，宁缺）+ `children()` 露出 + 右键截流（选中/备值/放行菜单）+ CursorMoved/CursorLeft 转发（高亮）+ P29 注释清旧文字。
- **T2** main.rs：`Msg::ToggleBookmark`（→ `self.toggle_bookmark()`，`b` 键同路）+ `Msg::CopyToClipboard { source, text }`（剪贴板 + `copy_receipt` 回执）两条镜像臂（PickLogFile 同款先例）。
- **~~T3~~** settings.rs：合并行菜单包裹（B）—— **2026-12-15 验收裁去掉**（还原）。
- **T4** 新锁（验收后 7 条）+ A/B + 全量验证（基线 578 → 585）/ clippy 0 / fmt 过。
- **T5** 记账（验收 O 组 + spec 回填节 + 本账）。

## 计划核实（事实，非估计）

1. **弹出面全走 `children()` 递归**：`paint_popups_in`（mod.rs:292）/ `dispatch_popup_in`（:341）/ `dispatch_popup_key_in`（:384）均递归 `children()`——菜单藏在 LogView 字段里只要 `children()` 露出即被根派发找到；弹层**命中即拥有**（Ignored 不回落），点外收起由框架 `dismiss_popup_at` 兜。
2. **右键现盘点**：仅表头一处（view.rs:2950 → `Msg::OpenColMenu`，「必须在左键筛选之前」评审注释在案）；行区右键现走 P29「不冒充左键」Ignored——本模块翻案的正是行区这一段，P29 注释随改（中键/其余键语义不动）。
3. **复制构造点**：`selected_text()` 三分派（Text=selection::copy_text / Cell=`cell_value(row,col)` / Row=LineAt+`sub_row_text`/`line_lossy`）+ 回执 `copy_receipt(CopySource)`（view.rs:3475，「已复制该行/已复制单元格」）——Row 臂抽 `row_value()` 方法后 selected_text 与右键备值**同一方法**。
4. **选中语义**：`self.selected = app.cur_selected()`（sync 单向）→ 左键点选产 Msg 回写 app；右键镜像同一条 Msg（build 时就地核 Msg 名）。合并行/合并视图 `merge_active` 时行菜单不出（T1 边界）。
5. **条目静态**（无 bind_label）→ 「夹 / 去书签」双态静态文案（Q1）；表格/原始双菜单（Q2）；无格点位（行号槽/展开区右键）复制单元格值=三级链 Cell→Row 兜底（`copy_source()` 既有语义）。
6. **共写文件纪律**：view.rs/main.rs 按路径 add + push 前无 patch worktree `--locked` 复验。

## 验收变更 (2026-12-15)

- 首跑缺陷: 行菜单零尺寸不可见 → `LogView::layout`/`sync` 补菜单转发 + `bind_theme`（2 复归锁）。
- 二轮用户反馈: ① 去掉合并源卡行右键（B 撤）；② 去掉表头右键入口（列管理只留「列…」按钮，两锁改判）；③ 菜单展开期 hover 屏蔽底层表格行（1 复归锁，A/B 修复前 `hover_row=3`）。最终 **585 绿**。

## 新锁设计（验收后 7 条，红线锁 2 条列首）

| 锁 | 断言 | A/B |
|---|---|---|
| `header_right_click_opens_no_menu`（红线·验收裁改） | 表头右键 → 零消息、零行菜单、`Ignored`（入口已去掉） | 恢复旧分支即红 |
| `header_right_click_opens_nothing_and_cols_button_is_sole_entry` | 表头右键/中键不开列管理；「列…」按钮左键仍发 `OpenColMenu` | 旧 D3 锁就地改判 |
| `right_click_does_not_disturb_left_gestures`（红线） | 右键后：文本选区原样、左键行选中/双击选词照常、右键不产左键动作 Msg | 右键误接左键分流即红 |
| `row_menu_copy_items_carry_same_values` | 右键行 X → 点「复制行」→ `Msg::CopyToClipboard` 文本 == `selected_text()` 行值逐字节；「复制单元格值」== `cell_value` | 备值换手搓即红 |
| `row_menu_bookmark_targets_right_clicked_row` | 右键前选中 Y、右键 X → 点条目 → `Msg::ToggleBookmark` 且 `selected==X`（目标=右键行） | 不选中即红 |
| `row_menu_popup_has_geometry_and_is_clickable_after_log_view_layout` | 布局后弹层真实尺寸 > 0 且首条可点命中 | 摘 `LogView::layout` 菜单布局精确红 `0×0` |
| `row_menu_follows_app_theme` | 暗色主题下弹层底 = 暗色 background | 摘 sync 转发或 bind_theme 精确红 |
| `open_row_menu_suppresses_underlying_row_hover` | 菜单展开期 CursorMoved 不点亮底层行 hover；菜单 hover/Enter 照常 | 摘短路精确红 `hover_row=3` |
| ~~`merge_row_menu_mirrors_remove_button`~~ | —（B 于 2026-12-15 验收裁去掉，锁删除） | — |

## 风险与边界

- 右键选中行是**新语义**（P29 翻案的正是它）：文本选区不动、仅 `selected` 指针跟随命中行（explorer 惯例）——红线锁盯着不越界。
- `children()` 露出菜单后焦点/hit 遍历会见到它们：菜单条目不在焦点链（框架注释明示）、`hit_area` 默认 None、dummy 子件零交互——零干扰面。
- 合并视图行右键 v1 不出菜单（特殊复制/书签语义）；Q3 指针语义记档，框架「右键透传 child」mini-delta 入池另议。
