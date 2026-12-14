# Capability Map: danqing-log UI 丰富化跟进（V1）

> **Status: proposed**（2026-12-13 提出，待用户批准）
> 依据：用户 2026-12-13 指示「danqing 框架近期 UI 丰富迭代了一版，loglens 跟进」+ 三问裁决——全面采纳 / 右键菜单 = 行右键 + 合并源卡 / 主题切换改分段控件。
> 上游：danqing `docs/specs/capability-map.md`「UI 丰富化（V1）」（2026-12-08 批准，已收官）——icon-set / surface / interaction-states / button / tabs / context-menu / empty-state / segmented-control 八模块；本地图是产品侧跟进 delta，只定模块边界、依赖方向与构建顺序，不写实现。
> 纪律：每个 module 按农场五阶段 spec → plan → build → review → code-simplify 推进；每阶段逐段点头。

## 现状事实

- LogLens lock 钉 `danqing#7813d1d3`（2026-09-28），落后 dev HEAD `e96d9f7`（2026-12-13）**171 笔**，丰富化批次整个未接入。
- danqing 自身依赖清单有变动（Cargo.toml +16 行）→ 复钉**不能**一行换 sha（单点换钉法失效前提），走正常 `cargo update -p danqing` + 全量验证。
- 171 笔未见破坏性删除，但「弹层键盘通道」等动过共用基建，零回归以 521 测试基线说话。

## 模块表

| Module id | 职责 | 依赖 |
|---|---|---|
| `framework-repin` | 复钉 danqing dev HEAD + 零回归（521 绿 / clippy 0 / fmt）；编译破口在跟进窗口内当场修 | — |
| `icon-adoption` | 图标化：高频按钮 icon+文字（`Button::icon`）、设置卡三页签 icon（`.tab_icon`）、accent 底前景统一走 `Theme::on_accent` | `framework-repin` |
| `interaction-states` | 禁用 / 加载态接线：导出中、过滤/搜索 job 在跑、打开管道索引中、购买/激活中、更新检查中——统一走框架共享辅助，不各写一套 | `framework-repin` |
| `visual-depth` | 软阴影层次：弹层族（显示列 / 字段查询 / 会话 / 导出格式）+ 设置卡 + 升级提示对话框 + toast 接 `push_soft_shadow` / `Theme::shadow_*` | `framework-repin` |
| `empty-state` | `EmptyState` 落点：无参启动空态、无搜索/过滤结果、会话卡空列表、字段分析未选、合并未加源等（清单在模块 spec 定） | `framework-repin` |
| `context-menus` | 右键菜单两落点：日志行右键（复制行 / 复制单元格值 / 加书签）+ 合并源卡右键（移除等既有动作） | `framework-repin` |
| `theme-segmented` | 设置常规页主题切换 Dropdown → `SegmentedControl`（深/浅两段） | `framework-repin` |

**构建顺序**：`framework-repin` → 其余六件互不依赖，可按价值序推进：`icon-adoption` → `interaction-states` → `visual-depth` → `empty-state` → `context-menus` → `theme-segmented`。

各模块 spec 落 `docs/specs/SPEC-ui-<module-id>.md`，plan/todo 落 `tasks/plan-ui-<module-id>.md` / `tasks/todo-ui-<module-id>.md`（沿用本仓既有命名）。

## 本轮边界（用户裁决 + 纪律）

- 全面采纳 = 上表七件全部进本轮；但每件仍逐模块五阶段，不并成一锅。
- **不动**：引擎（danqing-logfile）、数据格式（config.toml / state.json / columns.json）、免费/付费门控边界、正则/过滤语义。
- **不做**：Tooltip / Badge / 工具栏组件化（框架侧本轮已 deferred）；Ctrl+A / 三击（v1.0 旧裁决仍在）；右键菜单不做剪切/粘贴/删除类编辑动作；系统通知/通知中心（notice-visibility 既定边界）；版本号提升与发布链动作。
- 右键菜单是**翻案 v1.0「不做右键菜单」**（selection-copy spec 不做清单），2026-12-13 用户裁决推翻，本地图起生效。
- 每个新 / 改交互元素过 2026-12-07 交互反馈硬规则（hover / pressed / focus / disabled / 加载态至少其一）。

## 跨模块契约

- **图标一律 `IconKind`**，不自绘新图标；找不到合适图标就留纯文字，不硬凑。
- **右键菜单只镜像既有动作，不新开能力旁路**：复制走三级复制链同一取值路径（`sub_row_text` 等唯一构造点），书签动作保持免费（会话内书签免费、持久化付费的边界不动），不得绕过付费门控。
- **事件互斥红线**：右键按下不得干扰既有鼠标手势（双击选词 / 单元格复制 / 行选中 / 列宽手柄 / 文本框选）；命中测试与 paint 同源（selection 模块既定纪律）。
- **加载态与 AsyncJob 代次对齐**（search 代次拒覆盖既定语义），作业结束/作废必须收起加载态，不得卡死。
- **旧文字清扫**：换组件时顺手清旧注释与旧文案（「下拉」→「分段」等），家法「加新决定不清旧文字」不复发。
- 测试基线 **521 绿**（2026-10-07 实测），每模块结束不得低于基线；新增行为锁随模块走。
- 界面文案中文；`theme-segmented` 不改 config.toml 值格式（仍是 theme 键），只换控件。

## 已裁决的开放问题

| 问题 | 裁决 |
|---|---|
| 跟进深度 | 全面采纳（2026-12-13 用户） |
| 右键菜单落点 | 行右键 + 合并源卡（不做会话行右键）（2026-12-13 用户） |
| SegmentedControl 落点 | 主题切换（设置常规页深/浅）（2026-12-13 用户） |
| 复钉方式 | 正常 `cargo update -p danqing`（依赖清单有变，单点换钉法不适用）——机器判定，非用户裁 |

## 风险

1. **171 笔隐性行为变化**（弹层键盘通道 / 焦点 / hover 卫生）——复钉模块全量测试 + 实机冒烟（设置卡/弹层/搜索/导出各走一遍）兜底。
2. **右键菜单与既有鼠标手势互斥**是本地图最大行为风险——事件分流对抗锁 + Prove-It 先红；v1.0 有「按下作废选区」「越界行隐形选中」等病史，命中测试同源红线不破。
3. **加载态卡死**（作业在途但 UI 无回收）——以 AsyncJob 代次/取消路径为验收点，A/B 摘掉回收分支须精确红。
4. **付费门控旁路**（右键暴露本不该免费的动作）——契约锁：菜单动作集与既有免费动作集逐条对表。
5. 设置卡固定高（`PANEL_CONTENT_H` 守卫家族）内换控件越界——沿用既有可执行断言守卫。
