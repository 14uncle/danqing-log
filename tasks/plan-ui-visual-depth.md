# Plan: UI 跟进·visual-depth

- @author 十四叔
- @date 2026/12/14
- spec：`docs/specs/SPEC-ui-visual-depth.md`（已批准，Q1 合并源卡随壳纳入 / Q2 层次 lg/md/md 均按推荐）
- 性质：paint-only——零布局/行为改动；只动 `settings.rs` + `toast.rs` + 文档

## 关键设计：`SoftShadow` 委托壳（照 `Center` 先例）

卡片是纯框架 widget 树，底圆角矩形由 `UiBox` 内部画——产品侧唯一无侵入接法是
**外层委托壳**：paint 时先铺阴影、再委托子件（`push_soft_shadow` 契约 = 同层
先画阴影后画实体，靠绘制顺序遮叠）。委托面照 `danqing::widget::layout::center::Center`
**逐方法同款**（8 方法 + `children`/`children_mut` 双口 `slice::from_ref/from_mut`）：
sync / animate / layout / paint(+阴影) / paint_image / event / children / children_mut。
focus/IME/hit 等查询走 `children()` 遍历（Center 不实现也工作，同构成立）。

```rust
struct SoftShadow {
    elev: Elev,        // Md | Lg 两档 (Q2: lg/md/md)
    radius: f32,       // = 卡圆角 CARD_RADIUS
    shadow: Shadow,    // sync 每帧从 theme.shadow_* 取 (防烘死)
    child: Node,
}
```

- `card_shell(bg, body)` = 现壳 + `SoftShadow::md`（五浮卡：导出格式/显示列/字段查询/会话/合并源——Q1 随壳纳入）。
- `modal_card_shell(bg, body)` = 现壳 + `SoftShadow::lg`（设置卡 + 升级提示）。
- `CARD_RADIUS: f32 = 12.0` 常量抽出（`.radius(12.0)` 与阴影半径两处同源）。
- `toast.rs`：`shadow: Shadow` 字段随 `bg` 同步在 sync 取；paint 在 `push_rect(r, self.bg, RADIUS)` **之前** `push_soft_shadow(r, RADIUS, s.offset, s.blur_radius, s.color)`。
- 旧文字随改：`card_shell` 注释「与底层的区分交给 scrim 就够」→「scrim + 投影双层区分」。

## 任务分解

- **T1** `SoftShadow` 壳 + `Elev` 两档 + `CARD_RADIUS` 抽常量 + `card_shell`/`modal_card_shell` 接线（settings_card、upgrade_overlay 换 modal 档）+ 注释清旧文字。
- **T2** toast 接线（shadow 字段 + sync + paint）。
- **T3** 新锁 4 条 + A/B + 全量验证（基线 568，+4 预期 572）/ clippy 0 / fmt 过。
- **T4** 记账（验收 M 组入总清单 + spec 回填节 + 本账）。

## 计划核实（事实，非估计）

1. **`push_soft_shadow` 几何可精确预测**：8 层，`i=0` 最外层，`t = (8-i)/9`，`spread = blur*t`，层矩形 = `rect.inset(-spread).translate(offset)`，alpha = `color.a * (1-t) * (2/8)`——锁可逐层算期望值对拍 `instance_rects()/instance_colors()`（内省 API `RectBatch::instance_rects/colors/radii` 均 pub）。
2. **token 值**：md `(0,4)/16/α0.14`、lg `(0,8)/28/α0.18`（`LightTheme`；暗色/产品 Theme 委托同值）——大卡/浮卡的最外层外扩 = `blur*8/9`（md ≈14.2 / lg ≈24.9），可测可分档。
3. **委托面 = Center 同款 8 方法**（`center.rs:46-116` 逐方法核过）；focus/IME/hit 查询走 `children()` 遍历不需要壳实现（Center 同构不实现亦工作）。
4. **toast `paint(&self)`**——`shadow` 为普通字段、sync（`&mut self`）每帧写入，与 `bg` 同范式（`toast.rs:93` 先例）。
5. `Shadow` 从 `danqing::Shadow` 导入（`config.rs:19` 先例）；`Node` = `danqing::widget::Node`。

## 新锁设计（4 条，均 A/B 精确红）

| 锁 | 断言 | A/B |
|---|---|---|
| `card_shell_paints_soft_shadow_beneath_background` | 8 层阴影实例在卡底实例**之前**（顺序 + 计数） | 摘 `push_soft_shadow` 红 |
| `card_shadow_params_come_from_theme_token` | 8 层逐层 rect/alpha == `theme.shadow_md()` 公式值（零硬编码） | 换自定值红 |
| `modal_cards_use_lg_elevation` | 设置卡 + 升级卡阴影外扩 == `shadow_lg` 公式值（≠ md） | 摘档位区分红 |
| `toast_paints_soft_shadow_beneath_background` | toast 底之前 8 层阴影（token 几何） | 摘 toast 阴影红 |

## 风险与边界

- 阴影画在实体**外扩区**（`inset(-spread)`），不裁剪不进 layout——既有全部布局守卫天然不受影响；命中几何不变（阴影不进 `hit_area`）。
- 暗色黑阴影含蓄是 token 设计（框架 DarkTheme 即委托 LightTheme），不自定值修正——观感归 M 组人工验收。
- 并行会话隔离：零 main.rs/view.rs 改动；settings.rs 本就是本线活跃文件。
