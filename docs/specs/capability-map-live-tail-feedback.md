# Capability Map: live-tail 论坛反馈批

> 作者: 十四叔 · 日期: 2026-12-13 · 状态: **已批** (2026-12-13 用户 "go", 按推荐收)
> 流水线: 每模块 spec → plan → build → review → code-simplify (逐段推进, spec 写完不立即编码)
> 维护口径: danqing-log 转维护 (2026-11-17) 后首批缺陷任务; 三条按「缺陷可接」全接

## 来源: 小众软件论坛分发帖陌生用户 Jackxwb 回帖 (2026-12-13)

三条使用反馈 (原文):

1. 「实时看日志有点不太方便，不会自己滚动到最新的日志上。目前用下来实时日志，有卡死过两次，
   导致有时候没日志输出，不知道是程序卡了还是日志没输出，望优化」
2. 「噢对，好像窗口大小也没法调整？只能普通窗口、最大化，或者靠Window自己的左右分屏，
   没法自己拖拉调整」
3. 「以前有一款能秒开大文件，实时日志文件也能自动滚动的，忘记叫啥了到处找，名字都差不多」

## 模块表

| Module id | 职责 | 依赖 | 状态 |
|---|---|---|---|
| `live-tail-follow` | 实时追新自动钉底 (默认跟随 + stick-to-bottom; 单文件 + 合并时间线) | — | **已闭环** (2026-12-14 验收通过; 触发后续 `SPEC-bottom-clamp.md` 同验) |
| `window-resize` | 无边框窗口边缘拖拉调整大小 (danqing 框架层, 跨仓联动) | — | spec 未起 |
| `live-tail-liveness` | 卡死定根因修复 + 「卡了 vs 没输出」可辨 (追新心跳/状态指示) | — (T0 复现闸) | spec 未起 |

**Build order: `live-tail-follow` → `window-resize` → `live-tail-liveness`**
(主诉求先行; window-resize 全独立可穿插; liveness 根因未知带发现闸收尾。
follow 与 liveness 触碰的代码面几乎不重叠, 想先攻卡死可换序。)

## 地图级裁决记录 (2026-12-13 "go" 按推荐收; 要翻案就地批注)

- **Q1 合并时间线**: 归入 `live-tail-follow` (spec D4) 同批同语义, 不另立模块。
- **Q2 窗口拖拉产品级开关**: 走「框架机制 + WindowConfig 位**默认关**, danqing-log 显式开」
  —— 已上架 pomodoro 等存量产品行为零变化; 其他产品要开各自点头。落地细节
  `window-resize` spec 定。
- **Q3 liveness 复现不出卡死**: 降级收「心跳可辨 + 诊断日志」, 未复现记欠账, 不瞎猜修。
- **Q4 v1.5.x patch 发布**: 不进任何模块 spec; 三模块全闭后另行点头走发布链。

## 批级 Out of Scope

- 回帖 Jackxwb / 论坛互动 (对外动作, 用户本人另行处理)。
- 分发渠道信号登记 (calibration/领先指标账本) —— 若登记另行做, 不混进模块。
