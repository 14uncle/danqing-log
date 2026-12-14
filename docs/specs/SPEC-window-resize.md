# SPEC-window-resize: 无边框窗口边缘拖拽缩放

> 作者: 十四叔 · 日期: 2026-12-14 · 状态: **已实现 + 已验收** (2026-12-14 用户实机
> 「验收通过」; review 并账 (F1 滚动条让位) 后有一项复验待走, 见 §10)
> 流水线: spec → plan → build → review → code-simplify (spec 写完不立即编码)
> 所属: `capability-map-live-tail-feedback.md` 模块 **window-resize** (2/3)
> 来源: 小众软件论坛 Jackxwb 回帖 (2026-12-13):「好像窗口大小也没法调整？只能普通
> 窗口、最大化，或者靠Window自己的左右分屏，没法自己拖拉调整」
> 跨仓: 实现落 **danqing 框架** (机制层); danqing-log 只加一行配置 (D5)

## 0. 背景 (为什么做 / 为什么现在)

- 现状核实 (2026-12-14): 框架全平台 `with_decorations(false)` 自绘标题栏
  (`handler.rs:836`); `apply_windows_undecorated_style` 只经 winit 公共 API 加
  圆角/阴影 (`icon.rs:32-41`); **无 `WS_THICKFRAME` 改造、无命中测试、无
  `drag_resize` 接线** —— 无边框窗口的边缘拖拽**从未实现** (非回归, 非配置错)。
  winit 默认 resizable=true 故最大化/贴边分屏可用 —— 与用户描述吻合。
- 影响面: 同框架全部产品 (loglens / pomodoro / 未来新品) —— 所以修在框架层。
- 地图 Q2 已裁: **框架机制 + 配置位默认关, 产品显式开** (存量产品行为零变化)。

## 1. Objective

**用户故事**: 鼠标移到无边框窗口的边缘或角落 → 光标变成对应的双向缩放箭头;
按住拖动 → 窗口大小跟着变 (四边 + 四角)。最大化时不出现缩放光标、拖不动。

**成功的样子**: 五处手势 (上/下/左/右、四角) 全部可用且光标反馈正确; 未显式开启
的产品行为与今天逐字节相同。

## 2. D 裁决

### D1 机制 = winit 公共 API 拖拽 + 框架边缘命中

- `winit 0.30.13` 已有 `Window::drag_resize_window(ResizeDirection) -> Result`
  (registry 源码实证; 8 向含四角), winit 自带 `ResizeDirection → CursorIcon` 映射。
- 框架在 Handler 补**边缘命中**: 光标 (逻辑 px) 落在窗口逻辑尺寸的 **6px 条带**
  (角落 8×8 优先斜向) → 记 `resize_hover: Option<ResizeDirection>`; 左键按下且
  落在条带内 → `window.drag_resize_window(dir)` 并**吞掉**该次按下 (不分发给树)。
- **不碰** `WS_THICKFRAME`/不改 winit `resizable` 标志 —— 纯公共 API; 存量产品的
  系统级 resizable/maximize/snap 行为零变化。**平台**: 拖拽本体 Windows / X11 /
  Wayland 可用; macOS / iOS / Android 的 `drag_resize_window` 恒返回
  `NotSupported` (仅光标反馈, 按下退常规路径) —— 见 `WindowConfig::edge_resize` 文档。

### D2 配置位 = `WindowConfig.edge_resize: bool`【默认 false】

命名比地图里泛称的「resizable 位」更准: 它只控制**边缘拖拽层**, 与 OS 级
resizable/maximize/snap (今天已全部可用) 无关; 默认 false = 存量产品 (pomodoro 等)
行为零变化, 由配置默认值保证, 无需重打包验证。

### D3 交互反馈 (硬规则, 农场 2026-12-07)

- 悬停边缘 → 光标变缩放形 (框架 `CursorIcon` 扩 `EwResize`/`NsResize`/
  `NwseResize`/`NeswResize` 四变体 + `winit_cursor` 映射); `update_cursor` 里
  **边缘优先于控件光标** (条带内不显示 I 型/手型)。
- **无 `resize_hover` 状态** (实现修正, review Nit): 方向每帧由纯函数按位置重算;
  `cursor_inside` (CursorMoved→true / CursorLeft→false) 门掉出窗后的陈旧坐标
  (review O1; winit 0.30 无 `cursor_position()` 公共 API)。按下→拖动过程由 OS
  接管, 框架无拖拽状态。

### D4 门禁与互斥

- **最大化时整层禁用** (`window.is_maximized()`) —— 最大化窗口边缘不响应, 与原生
  标题栏窗口一致 (原生从最大化拖边会先还原, 该形态不在本批, 见 §8)。
- **只响应左键按下**; 拖拽期间其余事件照常 (OS 在缩放循环里, 由系统 modal loop
  接管, 框架无需挡)。
- **产品贴边禁令** (review F1 的教训, 框架文档 [WindowConfig::edge_resize] 同步):
  条带内不得放可交互内容 —— 已验证的代价清单: 贴右缘的可视滚动条必须按
  `danqing::EDGE_RESIZE_BAND` 内缩 (本批已在实现, 见 §10); 标题栏三键顶部 6px /
  NE 角、状态栏最下 6px、直方图/字段分析行最左 6px、过滤输入框顶 2px 不可点
  (标准代价, 接受); 「点外收起弹层」在窗缘一圈出现例外 (按下被吞, 不关弹层)。

### D5 产品接线

danqing-log `main.rs` 的 `WindowConfig` 字面量 (`main.rs:2004`) 加
`edge_resize: true` —— 本批唯一显式开启的产品; 其他产品要开各自点头 (地图 Q2)。

## 3. 范围

- **danqing (框架)**: `src/window/mod.rs` (WindowConfig 字段+默认) /
  `src/window/handler.rs` (边缘几何纯函数、MouseInput 拦截 ~:1012 按下分支、
  CursorMoved 更新 resize_hover、`apply_cursor` ~:684 边缘优先、CursorLeft 清态) /
  `src/event.rs` (CursorIcon 四变体) / handler 的 `winit_cursor` 映射。
- **danqing-log (产品)**: `src/main.rs` 配置一行。
- **跨仓链路**: danqing 三件套 → commit **先 push** → danqing-log
  `cargo update -p danqing` + lock 复钉 → 两仓分别提交。**lock 排序见 OQ2**。

## 4. Success Criteria (机器判据)

1. **方向纯函数表驱动** (`resize_zone(pos, logical_size) -> Option<ResizeDirection>`):
   9 区矩阵 (4 边/4 角/内部) × 两种尺寸; 角落优先; 6px/8px 边界精确 (含恰在边界值);
   小窗口 (尺寸 < 2×8px) 不 panic (全裁角落优先序);
2. 最大化/`edge_resize=false` → 恒 None (函数级门禁测试);
3. `CursorIcon` 四变体的 `winit_cursor` 映射单测;
4. **存量零回归**: danqing 全量测试绿; `edge_resize=false` 时 `edge_direction_at`
   **短路返回** (`判定恒 None`, 每帧零额外系统调用 —— review O3/N4 修正原
   「分支不可达」措辞); danqing-log 既有测试全绿不变;
5. danqing-log 配置已 `edge_resize: true` (代码断言面即字面量, 人工确认)。

(拖拽本体是 OS 交互, 机器不可测 → 人工验收 §5。)

## 5. 人工验收 (danqing-log dev 构建)

1. 悬停**四条边**: 光标分别变 ↕/↕/↔/↔ 缩放形; 按住拖动窗口随之缩放;
2. **四个角**斜拖 (光标为对角缩放形);
3. 拖到很小 / 拉很大 — 无崩溃、布局随窗口自适应 (既有布局行为);
4. **最大化时**: 边缘无缩放光标、拖不动 (系统层);
5. 跟随态日志区 (live-1k.jsonl + logfeed): 最外 6px 被条带占用后, 区内的滚轮/点击/
   文本选择照常; **拖动可见竖拇指正常滚动** (review F1 复验项 —— 条带让位后
   拇指整体移出条带, [w−12, w−6), 须再实机确认一次);
6. 合并视图、双主题同流程过一遍;
7. 存量产品侧证 (不重打包): pomodoro 等由默认 false 保证零变化 (仅记录, 不实测)。

## 6. Testing Strategy

- 框架单测: 方向矩阵纯函数 (表驱动 + 边界值) / 光标映射 / 门禁 (maximized、
  配置关)。Handler 集成层 (真 winit 事件) 不可测 —— 人工为主。
- danqing-log: 无新增测试 (配置一行); 既有 548 绿复核。

## 7. Boundaries

- **Always**: 中文注释/doc; 框架公开 API 经 `danqing/src/lib.rs` re-export;
  A/B 红; 三件套两仓各自绿。
- **Ask first**: 动 `WS_THICKFRAME`/平台私有消息 (本批路线明确不碰 —— 撞墙才回头谈)、
  改动现有产品配置、条带宽度偏离 6px。
- **Never**: 改 winit resizable 标志/装饰; 在 `edge_resize=false` 时引入任何可达新分支;
  弱化既有锁。

## 8. Out of Scope (Deferred)

- 最大化窗口拖边「先还原再缩放」的原生形态 (winit 需要额外处理, 撞需求再议);
- Windows 11 最大化按钮悬停的 snap-layouts 菜单; 双击标题栏最大化;
- 最小窗口尺寸约束 (本批无 min-size; 拖得过小的布局后果属产品既有行为);
- 非 Windows 平台的实机验收 (机制跨平台, 本批只验收 Windows)。

## 9. Open Questions

1. **条带宽度**: 6px (逻辑) / 角落 8×8 —— 推荐; 实机不适应调 (不阻塞)。
2. **跨仓 lock 排序**: 并行 repin 会话在 danqing-log lock 里留了未提交的
   `danqing → e96d9f7` 复钉; 本批复钉 (钉到含 edge_resize 的新 rev) 会把它并进
   同一 lock diff。**推荐: 先让 repin 会话收口 lock** (或你明确「并入」, 本批 diff
   顺带覆盖它并注明)。
3. `edge_resize` 命名 (vs 沿用地图泛称 `resizable`) —— 推荐按本 spec 的精确义。

## 10. 实现记 (build 阶段回填, 2026-12-14)

- **T1 (danqing)**: 新模块 `src/window/edge_resize.rs` —— `edge_direction` 纯函数
  (6px 边条带 / 角落 8×8 斜向优先 / 半开边界 / 门禁 / 极小窗口不 panic) + 5 支
  表驱动测试; `CursorIcon` 扩 `EwResize/NsResize/NwseResize/NeswResize` +
  `winit_cursor` 四臂 + 映射单测。**danqing 998 → 1004 lib** 全绿。
- **T2 (danqing)**: Handler 接线 —— `WindowConfig.edge_resize` (默认 false) +
  `edge_direction_at` (取 `last_real_size / scale`, 与布局同口径) +
  `update_cursor` 边缘优先 + `resize_cursor` 映射 + 左键按下拦截
  (`drag_resize_window` 成功即吞事件并记 activity, 失败退常规路径)。
  存量零回归由「默认 false ⇒ 分支不可达」构造保证, 全量测试绿。
  **顺带 (驱动内)**: `title_bar.rs:2275` 预存 `drain_collect` 新 lint
  (`msgs.drain(..).collect()` → `mem::take`), 一行收掉 (行为等价, title_bar 41 测绿)。
- **T3 (danqing-log)**: 配置一行 `edge_resize: true`; **patch 态**全量
  **548 绿** (lock 备份→patch on→测→关→逐字节复原, repin 会话 WIP 原样);
  产品侧 clippy (patch 态) 清。
- **当前工作树姿态**: `.cargo/config.toml` **patch 常开** —— 本机唯一能构建出
  `edge_resize` 的形态 (danqing 改动未提交)；验收期间任何 cargo 运行会把 lock
  改写成 path 记录, 属家法常态, 收口时关 patch + `cargo update` 复钉。
- **挂起 (OQ2)**: danqing **commit + push** 与 danqing-log **复钉 + 提交**两步
  待并行 repin 会话收口后执行 (避免把 repin 的 lock 改动混入本批 diff 的时序冲突)。
- **人工验收 (2026-12-14 用户实机: 七条全过, 「验收通过」)** —— patch 态构建;
  四边/四角拖拽、光标反馈、最大化禁用、条带外控件照常、合并视图与双主题全过。
- **review 并账 (2026-12-14, 双路均 REQUEST CHANGES → 全修)**: **两路独立锁定同一
  必修 F1 —— 右缘竖滚动条可视宽 6px 与缩放条带 6px 精确重合** (拖可见拇指 100%
  变成窗口缩放; 产品单测直调组件绕过分发, 548 绿结构性看不到)。用户裁「竖条
  内缩」→ 产品 `EDGE_GUTTER = danqing::EDGE_RESIZE_BAND` (框架导出常量),
  `v_scroll` track/hit 与行矩形/文本右缘/横滚范围全链收窄 6px; 新回归锁
  `vertical_scrollbar_keeps_clear_of_edge_resize_band` (A/B 摘让位精确红)。
  **框架侧同批修**: 常量导出 `EDGE_RESIZE_BAND` + WindowConfig 文档 (贴边禁令/
  平台表: Win/X11/Wayland 拖拽本体, macOS/iOS/Android 仅光标; 弹层例外) /
  `edge_direction_at` 短路+`cursor_inside` 门+`logical_viewport` 复用 /
  `resize_cursor` 8 向表驱动锁 (N1) / 角落 y 侧边界锁 (N3) / 默认 false 锚锁
  (N2) / 注释次序勘误 / spec 漂移清收。**对账**: danqing 1004 → **1006 lib**;
  产品 patch 态全绿 (main 增幅含并行会话新文件自带测试); clippy 0。
  **复验 (2026-12-14 用户实机「验收通过」)**: 「拖可见竖拇指」正常滚动 —— F1 修
  复确认, 五阶段 + 验收全闭; 唯一遗留 = 跨仓收口 (danqing push + 产品复钉,
  待 repin 会话)。
- **code-simplify (2026-12-14): 判定不动 (不为动而动)** —— 候选 ① `edge_direction`
  的 `enabled` 参数与调用方短路「双重门禁」合一: 不采 (纯函数里的门是唯一**机器
  可测**的锚 —— 红队 N2 实证 handler 接线不可测; 调用方短路只为省 `is_maximized`
  锁, 合并会让门禁失去测试面); ② `scale <= 0.0` 除零守卫: 保留 (防御)。
  review 轮已收口重复形状 (`resize_cursor` 单点映射 / `EDGE_GUTTER` 单一来源),
  本批无进一步行为零变化的简化项。两仓测试未改动全绿。
