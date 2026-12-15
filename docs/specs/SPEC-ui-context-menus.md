# Spec: UI 跟进·context-menus（模块 spec）— V1

- @author 十四叔
- @date 2026/12-15
- 状态：proposed（待用户批准）
- 上游：`docs/specs/capability-map.md`（UI 丰富化跟进 V1，已批准）模块 `context-menus`；**翻案 v1.0「不做右键菜单」**（selection-copy spec 不做清单，2026-12-13 用户裁决推翻）
- 性质：**纯入口模块**——菜单只镜像既有动作（复制走三级复制链同一取值路径、书签走 `toggle_bookmark` 同路），零新能力、零语义改动（原 B 合并源卡行右键菜单验收撤）

## Objective

日志行右键接框架 `ContextMenu`（图标+文字+快捷键列+禁用+分隔线、键盘导航、Esc/点外收起、光标锚点、`shadow_md` 投影全自带）：表格模式三目（复制行 / 复制单元格值 / 夹·去书签）+ 分隔线，原始模式两项。**原 ② 合并源卡行右键菜单已于 2026-12-15 验收被用户裁去掉**（见实现记 7）。

## 已核实事实（侦察所得）

1. **框架组件**（`widget/view/context_menu.rs`）：`ContextMenu::themed(theme, child)` 是**包子件的容器**——注册区内右键在光标处弹出；`MenuItem::new(label)/icon/shortcut(只显示不注册)/disabled(静态)/on_click(消息工厂)`；`has_actionable()` 有可点条目才弹；条目**全静态**（无 bind_label/bind_disabled——动态文案/随态禁用不可得）。
2. **分发语义（互斥红线命门）**：`ContextMenu::event` 的右键**吞掉且不透传子件**（`open_at` 后 `Consumed`；落空 `Ignored` 也不转发）——直接包住 LogView 会吞掉表头右键开列管理（D3 旧入口）。故：
   - **行菜单 = LogView 内部宿主**（`welcome` EmptyState 同款组合手法）：LogView 自己截行区右键（命中测试与 paint 同源），菜单本体 = 内嵌 `ContextMenu` 字段（包一个空壳子件），sync/layout/paint/event/popup 面委托 + `children()`/`popup_area`/`dismiss_popup_at` 露给框架根派发（键盘导航/点外收起照常）。**验收期用户裁掉表头右键入口（2026-12-15）**——现表头右键什么都不开，列管理只留「列…」按钮；内部宿主手法保留不变。
   - **~~合并源行菜单 = 树上包裹~~**（原 settings.rs `SwapWhen` a 侧包 `ContextMenu(merge_source_rows())`）：**2026-12-15 验收裁去掉**——源卡行恢复裸行集，右键不再出「移除」菜单（按钮仍是唯一入口）。
3. **既有动作盘点（镜像源）**：复制三源 `CopySource::{Text, Cell, Row}` + 回执文案（view.rs:3473，「已复制该行/已复制单元格」）——复制行/复制单元格值走同一取值路径（`row_content`/`sub_row_text` 唯一构造点，地图契约）；书签 `LogApp::toggle_bookmark()`（`b` 键同路，main.rs:1774）；移除 = `Msg::RemoveSelectedMergeSource`（D 闸「两源拒删指路」随行走）。
4. **右键现盘点（原始侦察，验收后已变）**：侦察时全仓右键处理仅表头一处（view.rs:2950 → 列管理弹层）；行区/RowList 右键为忽略（pick_list「右键不冒充左键」锁在案）。验收后：表头右键入口已裁去掉，行区右键 = 行菜单（本模块 A）。
5. **免费/付费边界**：书签动作 = 会话内书签**免费**（持久化付费边界不动，地图契约）；复制全授权态免费；原 B 合并源卡菜单已撤（2026-12-15），本模块无付费层菜单、**无门控旁路**。
6. **选中语义（设计决定）**：行区右键**先选中命中行**（`selected` 指针同左键点选，文本选区不触）再弹菜单——菜单目标 = 右键行（explorer 惯例）；「右键按下不得干扰既有手势」红线逐项保留（双击选词/单元格复制/左键行选中/列宽手柄/文本框选均不受影响）。

## 采纳清单

### A. 日志行右键菜单（LogView 内部宿主，模式分双菜单——Open Q2 推荐）

| 模式 | 条目 | 镜像动作 |
|---|---|---|
| 表格模式 | 复制行 | 三级链行兜底同路（`CopySource::Row`） |
| | 复制单元格值 | 双击单元格复制同路（`CopySource::Cell`，值 = 命中格完整值） |
| | ——分隔线—— | |
| | 夹 / 去书签 | `toggle_bookmark()` 同路（`b` 键；免费） |
| 原始模式 | 复制行 / —— / 夹 / 去书签 | 同上（无格不出「复制单元格值」——宁缺不硬凑） |

### ~~B. 合并源卡行右键菜单（树上包裹）~~（2026-12-15 用户验收裁决去掉）

原方案：settings.rs `SwapWhen` a 侧包 `ContextMenu(merge_source_rows())`，条目「移除」镜像按钮 `Msg::RemoveSelectedMergeSource`（D 闸随行）。**已撤**：`merge_source_rows()` 恢复裸行集，实现与 `merge_row_menu_mirrors_remove_button` 锁一并删除。

**不做（附理由）**：合并源卡行右键（2026-12-15 用户裁去掉）；剪切/粘贴/删除类编辑动作（地图边界）；会话行右键（2026-12-13 裁决表）；「切换显隐」等带目标歧义的新词（右键不改选中，显隐目标是「命中行」而移除目标是「选中行」——两套指针混一菜单是错位温床，v1 不做）；菜单项挂快捷键列（`Ctrl+C` 是三级链不是行复制，挂上误导——Q4）；自绘菜单翻版（有组件用组件）；表头右键开列管理（2026-12-15 验收裁去掉，列管理只留「列…」按钮）。

## Testing Strategy

- **红线锁（本模块第一优先）**：
  1. `header_right_click_opens_no_menu` —— 表头右键不得开列管理、也不得越界弹行菜单（验收裁改：入口已去掉）；另 `header_right_click_opens_nothing_and_cols_button_is_sole_entry` 锁「列…」按钮仍是唯一入口；A/B：恢复旧表头右键分支即红；
  2. `right_click_does_not_disturb_left_gestures` —— 右键后双击选词/左键行选中/列宽手柄照常（右键只动 `selected` 指针不动文本选区）。
- **镜像锁 / 回归锁**：
  3. `row_menu_copy_items_carry_same_values` + `row_menu_bookmark_targets_right_clicked_row` —— 复制值逐字节 == `row_value()`/`cell_value()`、书签目标 = 右键行；
  4. `row_menu_popup_has_geometry_and_is_clickable_after_log_view_layout` + `row_menu_follows_app_theme` —— 弹层有真实几何且首条可点命中、双主题流动（验收首跑回归，修复前精确红）；
  5. `open_row_menu_suppresses_underlying_row_hover` —— 菜单展开期 CursorMoved 不点亮底层行 hover（验收首跑回归，修复前精确红）。
- **随行走**：命中测试与 paint 同源纪律；基线 **578 绿** → 现 **585 绿**（+7 新锁，merge 镜像锁随 B 撤销）；双主题人工验收（O 组）。

## Success Criteria

1. A/B 清单落地；表格/原始两模式条目集如表；表头右键不开任何菜单（验收裁改锁）；「列…」按钮仍是列管理唯一入口。
2. 复制/书签两动作全部走既有取值路径与既有 Msg，零新能力；门控零旁路（既有 D 闸锁照绿）。合并源卡行右键已撤（B）。
3. 新锁 ≥4（含红线锁 2 条），全量 ≥578 绿（实测 585 绿）、clippy 0、 fmt 过。
4. 人工验收（双主题）：菜单光标锚点对位、hover 高亮/禁用压淡/键盘导航（↑↓/Enter/Esc）可用（交互反馈硬规则）、点外收起、遮叠正确（shadow_md 自带）；菜单展开期底层行 hover 静默。
5. 并行会话隔离：本模块动 `view.rs`（宿主）/`main.rs`（镜像 Msg 臂）——按路径 add + push 前无 patch worktree `--locked` 复验（[[parallel-sessions-dirty-tree]]）。

## Boundaries

- **Always**：镜像既有动作走同一取值路径/同一 Msg；右键互斥红线逐项过锁；清旧文字；机器锁 + 双主题实机。
- **Ask first**：动框架（右键透传 child / 条目动态绑定——Q3 delta 池）；新开任何动作能力。
- **Never**：剪切/粘贴/删除类编辑动作；会话行右键；绕付费门控；自绘菜单翻版。

## Out of Scope（Deferred）

- `theme-segmented`（地图最后一棒）；Tooltip/Badge（框架 deferred 不变）；版本号/发布链。

## 实现记（2026-12-15，与 spec 的分叉）

1. **P29 旧锁就地改判**（`right_and_middle_buttons_do_not_act_like_the_left_one`）：其「右键点行不得选中」正是被 2026-12-13 翻案的半边——锁不删，右键行区腿换新语义（Select 是菜单目标语义，精确面交 `right_click_does_not_disturb_left_gestures`），中键/⚙/左键对照原判据一字不动。
2. **复制值随信**（spec 说「同一取值路径」）：弹层内鼠标按下经 `dispatch_popup_event` **直达菜单节点、app 队列直送**（「命中即拥有」）——本地队列拦截不可行，故右键时按唯一构造点（`row_value()`/`cell_value()`）算好值存 `Rc<Cell>` 槽、条目闭包点击随信 `Msg::CopyToClipboard`。`row_value()` 从 `selected_text` 的 Row 臂抽出 = Ctrl+C 与菜单两路同源。
3. **main.rs +2 镜像臂**（`Msg::ToggleBookmark` / `Msg::CopyToClipboard`，PickLogFile 同款先例）：书签走 `toggle_bookmark()`（`b` 键同路）；复制臂只做 `copy_text_verified` 写盘 + `copy_receipt` 同文案回执。
4. **合并视图行右键 v1 不出菜单**（边界）：其复制 = 源文件切片、书签 = merge bundle 特殊语义，混入需另设镜像臂——按「不硬凑」记档，另议。**合并源卡行右键 B 于 2026-12-15 验收被用户裁去掉**（settings.rs 回裸 `merge_source_rows()`，镜像锁删）。
5. 表格菜单「复制单元格值」无格点位（行号槽/展开区）= 三级链 Cell→Row 兜底（`copy_source()` 既有语义），回执按实际来源不撒谎。
6. **验收首跑回归修复（2026-12-15）**：实机报「打开 .jsonl 和 .log，右键菜单都出不来」—— 根因 = `LogView` 是内部宿主，`children()` 露出只喂了根派发（`paint_popups`/`dispatch_popup_*`），**字段子节点的 `sync`/`layout` 不会自动到达**：菜单宽/条目行几何只在 `ContextMenu::layout` 里算，缺席则 `menu_size` 恒 0 / `rows` 空 ⇒ `popup_area()` 是零尺寸 Rect（仍 `Some`，旧冒烟锁只断 `is_some()` 测不到）；`bind_theme` 同理因 sync 未转发而暗色不流动。修 = `LogView::layout` 布局两菜单 + `LogView::sync` 转发 sync + `row_menu` 补 `bind_theme`。复归锁 2 条（修复前精确红：`Rect { size: 0×0 }` 与暗色底缺失），583→**585 绿**。
7. **验收反馈三条处理（2026-12-15，用户实机 O 组复验）**：① 合并源卡行右键「去掉这个」→ B 撤（见实现记 4）；② 表头右键「弹出的显示列面板」用户确认去掉表头右键入口 → 删 `LogView::event` 表头右键分支，列管理只留「列…」按钮；旧 D3 锁就地改判为 `header_right_click_opens_no_menu`（+ `header_right_click_opens_nothing_and_cols_button_is_sole_entry` 锁「列…」按钮存活）；③ 「右键菜单鼠标移动，hover 同时命中了表格行」→ `CursorMoved` 全树广播下菜单展开期继续算 `hover_row`；修 = 菜单开着时先转发菜单 hover，再清空本组件全部 hover 缓存短路（`open_row_menu_suppresses_underlying_row_hover`，A/B 修复前 `hover_row=3`）。最终三件套 **585 绿**（186+385+11+3）/ clippy 0 / fmt 过。

## 人工验收（2026-12-15 用户实机，双主题）—— ✅ 全过

清单原文 = `tasks/acceptance-pending.md` O 组（O1 表格行右键 / O2 原始行右键与行号槽兜底 / O3 入口与手势 / O5 键盘与收起 / O6 双主题；原 O4 合并源卡行右键已撤）。首跑撞出菜单零尺寸不可见（实现记 6），二轮用户反馈两条裁改（合并源卡行右键撤、表头右键入口撤）+ hover 串行修复（实现记 7），处理后复验通过。

## Open Questions

| # | 问题 | 建议 |
|---|---|---|
| Q1 | 「夹 / 去书签」标签：条目静态无 `bind_label`，随态文案不可得 | **「夹 / 去书签」双态静态文案**（自解释）；备选「切换书签」 |
| Q2 | 「复制单元格值」在原始模式/无格点位怎么办 | **模式分双菜单**（宿主在 LogView 手里，按模式路由零成本；raw 只出两项——宁缺不硬凑）；备选单菜单+三级链兜底（标签糊） |
| Q3 | 合并行右键不透传子件 → 右键不改选中，「移除」目标 = 高亮行（指针错位风险） | **已撤**（2026-12-15 用户裁去掉 B 合并源卡行右键；「右键先透传 child」不需要，delta 池条目随撤） |
| Q4 | 菜单项挂快捷键显示列？ | **v1 不挂**（`Ctrl+C` 是三级链不是行复制，误导多于帮助） |
