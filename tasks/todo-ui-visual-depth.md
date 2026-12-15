# Todo: UI 跟进·visual-depth

- @author 十四叔
- @date 2026/12/14
- spec：`docs/specs/SPEC-ui-visual-depth.md` ｜ plan：`tasks/plan-ui-visual-depth.md`

## 任务

- [x] T1 `SoftShadow` 委托壳（Center 同款 8 方法）+ `Elev` 两档 + `CARD_RADIUS` 抽常量；`card_shell`(md 五浮卡含合并源 Q1) / `modal_card_shell`(lg 设置卡+升级卡) 接线；card_shell 注释清旧文字（scrim+投影双层、阴影≠描边）
- [x] T2 toast 接线（shadow 字段 + sync 取 token + paint 阴影先画）
- [x] T3 新锁 4 条 + A/B 四连精确红 + 全量验证 **572 绿**（568+4）/ clippy 0 / fmt 过
- [x] T4 记账（验收 M 组入总清单 + 本文件；spec 人工验收节待实机后回填）

## 新锁与 A/B 记录

| 锁 | 抓什么 | A/B |
|---|---|---|
| `card_shell_paints_soft_shadow_beneath_background` | 8 层阴影在卡底之前（顺序+计数+token 几何） | 摘 `push_soft_shadow` **精确红** |
| `card_shadow_params_come_from_theme_token` | 8 层逐层几何/圆角/alpha == `shadow_md` token 公式（明暗双主题） | sync 换自定值（blur 15）**精确红**（归属精确：toast 照绿） |
| `modal_cards_use_lg_elevation` | 设置卡/升级单点 + 设置卡消费点 == `shadow_lg` 公式，反证 ≠ md | `Elev::Lg→Md` **精确红**（14.22≠24.89 报文直读） |
| `toast_paints_soft_shadow_beneath_background` | toast 底之前 8 层 token 几何 | 摘 toast 阴影**精确红**（「至少 10 实例，实得 2」） |

## 人工验收（✅ 2026-12-14 用户实机全过，双主题，零缺陷回填）—— 清单以 `tasks/acceptance-pending.md` M 组 M1–M5 为准

- [x] M1 设置卡 + 升级提示：悬浮层次清晰（lg 档）、阴影与卡圆角同心、无色带脏感
- [x] M2 弹层族（导出格式/显示列/字段查询/会话/合并源）：md 档投影，与设置卡拉开层次差
- [x] M3 toast：浮在模态之上仍有自明的悬浮分离感
- [x] M4 暗色主题：黑阴影「有而不噪」（token 设计含蓄，不脏即可）
- [x] M5 回归眼：无描边复活、hover/交互反馈照旧、阴影不遮内容

## 阶段记账

- 实测测试数：**572 绿**（186 lib + 372 main + 11 genlog + 3 keygen；基线 568 + 4 新锁）。clippy 0 / fmt 过。改动面 = `settings.rs` + `toast.rs` + 文档族；main.rs/view.rs 零触碰。
- review：**APPROVE，零 Critical / 零 Required**（五轴，2026-12-14）。FYI×2 记档不修：锁内阴影层公式与框架 `push_soft_shadow` 同源（契约锁语义，框架改公式即红——有意）；toast 锁内联公式与 settings 辅助重复 ~10 行纯公式（跨模块测试工具化不值）。
- code-simplify：`painted_card` 返回元组收成 `PaintedCard` 小结构（clippy `type_complexity` 当场抓住的一刀）；其余判不动。判收口。
- 人工验收：**2026-12-14 用户实机 M 组五条全过**（双主题，零缺陷回填），acceptance-pending / spec 已回填。
- 提交：**待用户点头**；按路径 6 件（`src/settings.rs` + `src/toast.rs` + SPEC/plan/todo + acceptance）。`Cargo.lock` 零改动。
