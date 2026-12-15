# Plan: UI 跟进·icon-adoption

- @author 十四叔
- @date 2026/12/14
- spec：`docs/specs/SPEC-ui-icon-adoption.md`（已批；Open Q 按推荐收：Q1 自绘钮本轮不做 / Q2 快捷键=`List` / Q3 付费层=`Star`）

## 任务序

### T1 框架按钮图标接线（settings.rs）

- 8 钮加 `.icon(kind)`：恢复默认 `Retry` / 删除 `Trash` / 加源… `Plus` / 移除 `Trash` / 退出合并 `Logout`|返回合并 `Back` / 激活 `Check` / 获取付费层 `Star` / 已有 key？去激活 `Key`。
- `format_btn` helper 若被复用钮共享，扩参数而不是复制样式。
- 注意：按钮增宽 ≈20px/钮 → 先看 `merge_time_edit_row_fits_card_width` 等既有守卫是否红。

### T2 页签图标（settings.rs:136-139）

- `.tab("常规").tab_icon(Settings)` / `快捷键→List` / `许可→Key` / `关于→Info`（`.tab_icon` 附着最近一次 `.tab`）。
- 页签栏宽度增长 → 设置卡布局守卫复跑。

### T3 on_accent 清扫

- settings.rs 清单点位 `Color::WHITE` → 每帧主题绑定的 `theme.on_accent()`；`format_btn` 标签闭包同源改。
- `pick_list.rs:226`、`analysis_panel.rs:304-305` 同步；清 `pick_list.rs:223-225` 过期注释。
- 保留例外：算符双底钮 / ±步进灰底钮 / `CheckboxColors` 反白样式。

### T4 锁与验证

- 新锁 ≥3：accent 底标签 == `on_accent`（明暗双主题）；页签图标不越设置卡；（可选）布局宽守卫已覆盖。
- 全量 `cargo test` ≥548 绿、clippy 0、fmt 过。
- 注意当前 `patch` 模式开着（并行会话），构建走本地兄弟仓（danqing = e96d9f7，与钉版同 rev）——**提交前 `git checkout -- Cargo.lock` 还原 git 态**。

### T5 记账

- 验收记 `tasks/acceptance-pending.md` 新组（K 组，双主题）；todo 回填；review + code-simplify 按家法。

## 风险与对策

1. 图标增宽撞布局守卫 → 收 padding/间距，不删守卫。
2. 标签色烘死在构造期（既有教训）→ 一律 `bind_color`/`bind_theme` 每帧取。
3. 并行会话共写：只碰 settings.rs / pick_list.rs / analysis_panel.rs；提交按路径。
