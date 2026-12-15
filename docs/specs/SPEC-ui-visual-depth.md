# Spec: UI 跟进·visual-depth（模块 spec）— V1

- @author 十四叔
- @date 2026/12/14
- 状态：proposed（待用户批准）
- 上游：`docs/specs/capability-map.md`（UI 丰富化跟进 V1，已批准）模块 `visual-depth`
- 性质：**纯视觉层次模块**——零行为/布局改动（阴影是 paint-only，不进 layout）；弹层族卡片与 toast 接框架软阴影原语，浮层从「scrim 一层区分」升到「scrim + 投影」双层区分

## Objective

把复钉后可用的阴影绘制原语用到 LogLens 浮层：`RectBatch::push_soft_shadow` + `Theme::shadow_*` token。接入点极少——全部卡片同壳（`card_shell` 单点覆盖七张卡），外加 toast 一个自绘底。层次分配：模态大卡 `shadow_lg` / 弹层浮卡 `shadow_md` / toast `shadow_md`（见 Q2）。

## 已核实事实（侦察所得）

1. **框架原语**（`danqing/src/render/rect.rs:138`）：`RectBatch::push_soft_shadow(rect, radius, offset, blur, color)` —— 轮廓外多层递减 alpha 圆角矩形伪模糊（`SOFT_SHADOW_LAYERS = 8` 层，由外到内），整体平移 `offset`；**与实体同层、阴影先画实体后画**，不 `push_layer`；`blur <= 0` 退单层硬投影。与 dropdown/context_menu/empty_state 三个框架消费点同款手法。
2. **主题 token**（`theme.rs`）：`Theme::shadow_sm/md/lg() -> Shadow { offset: Point, blur_radius: f32, color: Color }`，trait 默认值 sm `(0,1)/4/α0.08`、md `(0,4)/16/α0.14`、lg `(0,8)/28/α0.18`（黑）。**DarkTheme 与产品 `config.rs` 的 Theme 实现都委托 LightTheme = 明暗同参**（框架设计如此，不自定值——「产品优先复用框架 token」）；暗底上黑阴影偏含蓄，观感归人工验收。
3. **产品接入点恰好两处**：
   - **`card_shell`（settings.rs:82）= 七张卡同形壳**：设置卡 / 升级提示 / 导出格式 / 显示列 / 字段查询 / 会话 / 合并源——单点接阴影即全覆盖（地图点名六处 + 合并源自动同壳，见 Q1）。
   - **`toast.rs:131`** 自绘底 `push_rect(r, self.bg, RADIUS)`——阴影插在它之前；`self.bg` 已是 sync 每帧从主题取的范式（`SubmitInput.submit_accent` 同款），阴影参数照抄该范式**不构造期烘死**（既有教训）。
4. **框架范式参考**：dropdown 弹层 `shadow_md`、context_menu `shadow_md`、empty_state 动作钮 `shadow_sm`；框架锁 `popup_paints_shadow_beneath_base` / `popup_paints_shadow_then_grounded_layers` 在案（产品锁照此形态设计）。
5. **旧文字一处需随改**：`card_shell` 注释「**不描边**……与底层的区分交给 scrim 就够」——加投影后区分是 **scrim + 投影双层**，注释要补写（家法「加新决定不清旧文字」）。描边本身仍不做（用户 2026-09-13 裁定，阴影≠描边，不动）。

## 采纳清单

| # | 落点 | token | 实现 |
|---|---|---|---|
| A1 | 设置卡 + 升级提示对话框（居中模态大卡） | `shadow_lg` | `card_shell` 大卡档（见 A3 形态） |
| A2 | 弹层族五卡：导出格式 / 显示列 / 字段查询 / 会话 / 合并源 | `shadow_md`（框架 dropdown/context_menu 同款） | `card_shell` 浮卡档 |
| A3 | 单点实现形态 | — | 阴影画在卡壳圆角底**之前**（同层先画）；参数 sync 每帧从 `theme.shadow_*` 取缓存（防烘死）；两档 = 壳函数带 token 档位参数（小变体，不开新抽象层） |
| A4 | toast 浮层 | `shadow_md` | `toast.rs` paint 在 `push_rect` 前插 `push_soft_shadow`；参数 sync 缓存同 A3 |

**不做（附理由，不硬凑）**：按钮/行 hover 投影（地图范围是浮层层次）；empty-state 动作钮投影（框架 `EmptyState` 自带 `shadow_sm` + `action_elevated` 开关，归下一模块）；context-menus（框架 `context-menu` 自带 `shadow_md`，归 context-menus 模块零成本获得）；自定阴影色值/半径（token 走框架，不自定）。

## Testing Strategy

- **新锁（≥4）**：
  1. `card_shell_paints_soft_shadow_beneath_background` —— 画卡断言：卡底圆角矩形**之前**有 8 层阴影实例、几何 = `shadow_md` token 推出的外扩/平移/alpha（照框架锁 `popup_paints_shadow_beneath_base` 形态）；A/B 摘 `push_soft_shadow` 精确红。
  2. `card_shadow_params_come_from_theme_token` —— 阴影实例几何逐项 == `theme.shadow_md()` 计算值（offset/blur/color 派生），不硬编码常数；A/B 换自定值精确红。
  3. `modal_cards_use_lg_elevation` —— 设置卡/升级提示的阴影外扩对应 `shadow_lg`（blur 28）而非 `shadow_md`（16）——层次分配锁；A/B 摘档位区分精确红。
  4. `toast_paints_soft_shadow_beneath_background` —— toast 同形态锁；A/B 精确红。
- **布局守卫复跑**：阴影 paint-only 不进 layout——既有宽守卫/高度守卫（`panel_contents_fit_fixed_height` 家族、`license_buttons_row_fits_card_width` 等）必须照绿。
- 基线 **568 绿**（2026-12-14 实测），测试断言不得为凑绿而松弛。
- 双主题人工验收（M 组，记 `tasks/acceptance-pending.md`；**暗色黑阴影含蓄是 token 设计**，验收看层次是否「有而不脏」）。

## Success Criteria

1. A1–A4 落地；`card_shell` 的「交给 scrim 就够」注释随改为双层区分表述。
2. 阴影参数全部来自 `Theme::shadow_*` token（零自定色值/半径）；sync 每帧取值（零构造期烘死）。
3. 新锁 ≥4，全量 ≥568 绿、clippy 0、fmt 过。
4. 人工验收（双主题）：浮层有清晰悬浮层次但不脏（伪模糊无色带可憎）、暗色下有而不噪、圆角阴影与卡圆角同心、无描边复活。
5. 并行会话隔离：只动 `settings.rs`（card_shell 及其测试）/ `toast.rs` 与新增文档；`view.rs`/`main.rs` 不碰。

## Boundaries

- **Always**：token 走框架不自定；构造期不烘死（sync 取值）；改注释顺手清旧文字；机器锁 + 双主题实机。
- **Ask first**：要动框架（改 token / 原语）；要碰 `view.rs`/`main.rs`；阴影要进 layout（改变命中几何）。
- **Never**：借阴影复活描边（用户 2026-09-13 裁定不描边）；阴影参数硬编码；为同步瞬时小件（按钮）加投影。

## Out of Scope（Deferred）

- empty-state 模块的 `EmptyState` 接入（动作钮 `shadow_sm` 由框架自带，随模块走）。
- context-menus 模块（框架 `context-menu` 自带 `shadow_md`）。
- 版本号/发布链。

## 人工验收（2026-12-14 用户实机，双主题）—— ✅ 全过

清单原文 = `tasks/acceptance-pending.md` M 组（M1 大卡 lg 层次 / M2 浮卡 md 层次 / M3 toast 分离感 / M4 暗色有而不噪 / M5 回归眼），五条一次全过，零缺陷回填。落地与 spec 零分叉（新锁 4 条 = 计划数）。

## Open Questions

| # | 问题 | 建议 |
|---|---|---|
| Q1 | 合并源卡是 `card_shell` 第七张壳但不在地图点名六处里——随壳自动接阴影还是特判排除？ | **自动纳入**：同壳同族一致观感，单点实现天然覆盖，排除反而要写特判 |
| Q2 | 层次分配表：大卡 `shadow_lg` / 浮卡 `shadow_md` / toast `shadow_md`（推荐），还是全部 `shadow_md` 一档更简？ | **推荐 lg/md/md**：居中模态大卡与小浮卡的悬浮高度本就不同，一档会抹平层次（模块名就是「层次」） |
