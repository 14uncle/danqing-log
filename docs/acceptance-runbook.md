# LogLens 人工验收手册 (live-tail 批)

> 作者: 十四叔 · 日期: 2026-12-14 · 状态: 现行
> 覆盖: `SPEC-live-tail-follow` 人工验收九条 + `SPEC-bottom-clamp` 五条 + review 观测两条
> + `SPEC-live-tail-liveness` 七条 (F 组)
> 记账: 勾各 `tasks/todo-*.md` 末节; 实机缺陷记回本手册 §5

## 0. 一页速查

| 项 | 位置 / 命令 |
|---|---|
| 测试素材 | `release-archives/log/demo/` (见 §1) |
| 喂料工具 | `python tools/logfeed.py <文件> [选项]` (或把文件拖到 `tools/logfeed.bat`) |
| 构建 | `./tools/run-log-dev.bat` (仓根下) —— **重建后的进程才是新代码**, 旧进程行为不代表当前树 |
| 判据出处 | spec 各节; 本手册 §3 逐步列「操作 → 预期」 |

## 1. 测试素材 (release-archives/log/demo/, 不进 git)

| 文件 | 内容 | 用途 |
|---|---|---|
| `live-1k.log` | 明文 .log, 初始 6202 行 / 1 MiB (ISO ts + level + req_id, 日期 2026-09) | 单文件跟随主力; 轮转 |
| `live-1k.jsonl` | JSONL, 初始 3927 行 / 1 MiB (嵌套 user 对象可展开) | 表格模式 / 展开跟随 |
| `short-10.log` | 10 行短文件 | 短文件整页可见 (bottom-clamp D4 / 原验收 9) |
| `merge-3src/` | src0.jsonl (4885 行, ISO 串 ts, 偏移 −3.4s) / src1.log (6499 行, .log ISO-8601 Z, 偏移 −1.7s) / src2.jsonl (5195 行, epoch 数 ts, 偏移 0) + `truth.txt` 真值表 | 合并活日志; req_id 每 997 行一条**跨源同值** = 追踪弹药 |
| `README.txt` | 同目录速查 | — |

- **行数会因喂料而增长** (`live-1k.log` 已被喂过 ~900 行; `live-1k.jsonl` 也长过), 属正常;
  要原始底料用仓内 genlog 重建:
  ```
  target/debug/genlog.exe <输出> 1                          # 明文 .log (MiB 必须是正整数)
  target/debug/genlog.exe <输出> 1 --jsonl --nested         # JSONL
  target/debug/genlog.exe --merge <目录> 1 3                # 三源合并 fixture + truth.txt
  ```
- 底料时间戳都在**过去** (2026-09); logfeed 写当前时间 —— 追加行自然排到尾部 (合并排序正确)。

## 2. 测试工具: tools/logfeed.py

```bash
# 基础: 250ms 一行, 级别混入 (WARN/ERROR/FATAL 周期出现, 直方图可跟)
python tools/logfeed.py ../release-archives/log/demo/live-1k.jsonl --format jsonl
```

| 选项 | 说明 |
|---|---|
| `--interval 0.25` | 每拍间隔秒 (对齐 app 的 250ms 增长轮询) |
| `--lines 1` | 每拍行数 |
| `--count 0` | 拍数, 0 = 无限 (Ctrl+C 停) |
| `--format log` | `YYYY-MM-DD HH:MM:SS LEVEL msg` (明文 .log 用) |
| `--format iso` | `YYYY-MM-DDTHH:MM:SS.mmmZ LEVEL msg` (**合并时间线的 .log 源必用**) |
| `--format jsonl` | `{"ts":"…","level":"…","msg":"…"}` (**JSONL 文件必用**) |
| `--rotate-every N` | 每 N 行把目标改名 `<目标>.1` 并新起空文件 (logrotate 形态) |
| `--burst MIB` | **压测**: 每拍一次性写入 MIB 兆字节 (不做逐行打印/轮转; 默认 0=关) |
| `--giant-line BYTES` | **压测**: 每拍写一行约 BYTES 字节的巨行 (取代常规行; 默认 0=关) |
| `--seed N` | 固定随机种子 (可复现) |

**三个坑 (都踩过)**:
1. **喂料文件必须与 app 里打开的是同一个** —— 喂错文件 = 界面毫无变化。开局横幅打印
   `-- target: <绝对路径> (exists|creating)`, 先对一眼再喂。
2. JSONL 忘带 `--format jsonl` → 行进了文件但不是 JSON, 表格模式显示为不可解析行。
3. **路径要整段复制, `...` 不是省略号** —— 在 PowerShell/cmd 里 `...` 是字面目录名
   (`FileNotFoundError` + 横幅显示 `(creating)` 即踩中)。以下所有命令均按仓根完整路径书写。

## 3. 分步验收

> 前置: 在**仓根** (`F:\github\farm01\danqing-log`) 跑 `./tools/run-log-dev.bat`
> 重建并启动 (脚本在 `tools/` 下, 不在仓根; 漏写 `tools/` 会报
> `not recognized as a name of a cmdlet`)。每步「预期」不过 → 停, 记 §5, 不要凭猜继续。

### A 组: 跟随基础 (live-tail 验收 1–4)

1. **零操作跟新**: app 打开 `live-1k.jsonl`; 起
   `python tools/logfeed.py ../release-archives/log/demo/live-1k.jsonl --format jsonl`。
   预期: 打开即落**视口底** + 状态栏 `· FOLLOW`; 新行持续把视口钉在最新, 底栏行数
   `N/N` 随喂料增长。
2. **上滚脱钉**: 滚轮上翻 ~100 行。预期: 视口不动跟随, `· FOLLOW` 消失; 喂料继续但
   视口不被拽走。
3. **回底重钉**: 一路滚回底部。预期: `· FOLLOW` 自动回来, 再次钉尾。
4. **`f` / End 回归**: 按 `f` 人工关/开跟随 (开即跳底); End 跳底并恢复跟随。预期与
   live-tail 批之前一致。
5. **搜索不被拽**: 搜一个中部命中 (如 `/` 后输 `heartbeat`), 跳转后继续喂料。预期:
   停在命中处, 不被拽回底部。
6. **双主题**: 切浅色/暗色, 状态栏 `· FOLLOW` 字样两主题均可辨。

### B 组: 贴底钳制 (bottom-clamp 验收 1–5)

1. **视口被填满**: app 打开 `live-1k.jsonl` + logfeed 跟随。预期: 最新一批行**贴满**
   视口底 (空白在上不在下); 不再出现「最新行占第一行 + 下方整片留白」(原缺陷形态)。
2. **滚动条到底**: 拖滚动条到最底。预期: 内容底与视口底对齐, 无下方留白; 继续喂料钉尾。
3. **窗口缩放 (双向、跟随中)**: 跟随态下**缩窗**再**扩窗** (拖边框), 各一次。预期:
   缩窗 → 仍钉最新 (尾部不离视口); 扩窗 → 一帧内自愈、不露白; `· FOLLOW` 全程在。
4. **短文件整页**: 打开 `short-10.log`。预期: 十行整页可见于顶部 + `· FOLLOW` 在
   (10 行 ≤ 一屏, 无「末行顶首行」)。
5. **原判据回归**: A 组 2/3/5 在视觉底口径下重验一遍 (上滚脱钉 / 回底重钉 / 搜索不被拽)。

### C 组: 合并活日志 (live-tail 验收 5)

1. 打开 `merge-3src/src1.log` → Ctrl+M 进合并 → 加入 `src0.jsonl`、`src2.jsonl`。
   预期: 进合并即钉时间线尾 + `· 跟随`; 三源时间乱序正确归并 (对 `truth.txt` 抽查时间序)。
2. 开三个终端分别喂三源 (**注意格式**; 路径整段可用, 勿缩写成 `...`):
   ```
   python tools/logfeed.py ../release-archives/log/demo/merge-3src/src1.log   --format iso
   python tools/logfeed.py ../release-archives/log/demo/merge-3src/src0.jsonl --format jsonl
   python tools/logfeed.py ../release-archives/log/demo/merge-3src/src2.jsonl --format jsonl
   ```
   预期: 新事件贴底钉尾; 上滚 → `· 跟随` 消失; 回底 → 重钉。
3. **追踪**: 对某条 `req_id` (fixture 每 997 行一条跨源同值) 发起追踪。预期: 命中跨源
   汇总, 视口跳到锚行, 且**脱钉** (之后新事件不把追踪中的你拽回尾)。

### D 组: 轮转 (live-tail 验收 8)

```
python tools/logfeed.py ../release-archives/log/demo/live-1k.log --rotate-every 50 --interval 1
```
预期: 轮转 (旧内容 → `.1`, 目标位新起) 瞬间视口**不断跟**, 钉新文件尾部; 底栏给
「文件已截断/轮转」提示。

### E 组: review 观测两条 (判读用, 不阻断)

1. **过滤在途重钉被交卷撤销**: 跟随中应用过滤 (结果落地前) → 期间滚到底重钉 → 交卷
   后回顶脱钉。预期: 规则一致 (交卷=脱钉); 若要「继续追过滤结果」需交卷后再滚一次底。
   记感受即可。
2. **拖条重钉后选中不跟**: 拖滚动条到底 (重钉) 后, 选中仍留在原处。预期: T17「抓条不动
   选中」不变量优先; 下一拍追加才把选中带到尾部。记感受即可。

### F 组: 追新心跳 / 受阻 / 卡死可辨 (liveness 验收 1–7)

> 判读规则 (本组核心): **秒表在走 + 行数不动 = 真没输出; 秒表停 = UI 线程卡死;
> `· 追新受阻` = 拿不到输出**。心跳是**累计运行时长** (`00:12:34` = 启动后 12 分 34 秒),
> 不是墙钟 —— 它跳着走说明进程活着, 停止前进即冻结。

1. **心跳在走**: app 打开 `live-1k.log` + logfeed 跟随。预期: 底栏 `· FOLLOW 00:00:12`
   每秒前进。**停掉 logfeed** → 行数不动, 秒表**照走** —— 这就是「没输出」的可辨形态。
2. **喂料同行数走**: 恢复 logfeed。预期: 行数随拍增长, 秒表不中断。
3. **卡死可辨 (强制卡顿闸)**: 关掉 app, 在**仓根**带环境变量重启 (PowerShell):
   ```
   $env:LOGLENS_DEBUG_STALL_MS=3000; ./tools/run-log-dev.bat
   ```
   预期: 启动后约 0.1 秒 (第 5 帧) UI **停 3 秒**, 期间秒表停住; 恢复后底栏秒表
   跳进 3 秒。日志 (`target/debug/logs/`) 有两条: `调试强制卡顿 3000ms` 与
   **`UI 主线程卡顿 3.xxx s (上次停在阶段: debug_stall)`** (后者来自通用断档检测器
   —— 演示的就是生产同一条通道)。**关掉环境变量再重启**恢复常态。
   注: 该开关只在 debug 构建生效 (release 版忽略), 验收走 dev 构建不受影响。
4. **追新受阻**: 被 tail 的文件**删不掉、也改不了名** —— app 正持有它 (Windows
   共享区不含 delete), 属常态、不是缺陷。改用「拒绝读」制造同一种失败: 路径与
   元数据还在, 只有**新开的读句柄**被拒 —— 正是 `FileStat::of` 的失败面。
   ```powershell
   icacls ..\release-archives\log\demo\live-1k.log /deny "$($env:USERNAME):(R)"
   ```
   预期: ≥2 秒内底栏出现 `· 追新受阻` (心跳继续走、行数不动); 恢复:
   ```powershell
   icacls ..\release-archives\log\demo\live-1k.log /remove:d "$($env:USERNAME)"
   ```
   预期: ≤250ms 提示消失, 喂料照常续长。期间 logfeed 若仍开着: 旧句柄还能写,
   **重开**才失败 —— 先停喂料再验最干净。
5. **合并态**: 按 C 组起三源合流。预期: `· 跟随 00:00:NN` 同语义; 单源断流时
   `· 断流 N 源` 与心跳**并存** (两者是不同事实: 一个源停了 vs 进程活着)。
6. **压测复现尝试 (D5)**: 三种形态各 5 分钟, 期间看日志有无「UI 主线程卡顿」:
   ```
   python tools/logfeed.py ../release-archives/log/demo/live-1k.log --burst 1 --interval 0.5
   python tools/logfeed.py ../release-archives/log/demo/live-1k.log --giant-line 200000 --interval 1
   python tools/logfeed.py ../release-archives/log/demo/live-1k.log --lines 500 --interval 0.25
   ```
   表格模式 / 明文模式各扫一轮, 过滤开与关各一轮。**复现与否都回填 spec §10** ——
   复现 = 转根因修复; 未复现 = 记欠账 (地图 Q3), 不瞎猜改。
7. **双主题 + 两种视图**: 心跳/受阻串在浅色、暗色、Raw、Table 下均可辨, 不挤压
   行数/过滤/搜索等既有段 (窄窗也扫一眼 —— 串尾的 `· 追新受阻` 不得被右侧按钮盖住)。

> **判日志时注意 (review 并账)**: `UI 主线程卡顿` 只记 1s–30s 的 gap。拖标题栏、
> 边缘缩放、原生「打开/另存为」对话框、托盘菜单期间主线程在 OS 模态循环里,
> **本来就不 tick** —— 但它们的停顿时长已在上界内也可能被记 (1–30s), 对照操作
> 时间排除即可; 超过 30s 的 gap (睡眠/休眠恢复) 不记。帧内慢活另有一条
> `UI tick 本体耗时 … (阶段: tail_append 等)` —— **阶段名指向哪, 慢活就在哪**。

## 4. 常见问题

| 现象 | 先查 |
|---|---|
| 界面完全不动 | logfeed 横幅路径 vs app 打开的文件是否同一个 (§2 坑 1) |
| 跟丢了但没按键 | 点行/展开/Home/跳搜索/跳书签都会设计性脱钉 (D2 修订); 看状态栏有无 `· FOLLOW` |
| 表格模式出现怪行 | 是不是喂了默认 log 格式进 .jsonl (§2 坑 2) |
| 合并不收新行 | 合并 `.log` 源必须 `--format iso`; 且时间戳晚于底料 (logfeed 天然满足) |
| `FileNotFoundError` + 横幅 `(creating)` | 路径里带字面 `...` (§2 坑 3) 或父目录不存在; 整段复制完整路径 |
| 短文件行数不是 10 | `short-10.log` 被喂过料; 重建: 从 `live-1k.log` 截前 10 行, 或照 §1 genlog 重生成 |
| 行数不动, 不知道是卡了还是没输出 | 看底栏心跳: 秒表在走 = 真没输出 (或 `· 追新受阻`); 秒表也停 = 卡死, 查 `target/debug/logs/` 里「UI 主线程卡顿」条目的阶段名 |
| 行为与预期不符且构建是旧的 | `./tools/run-log-dev.bat` (仓根下) 重新构建后重启再验 |
| `./run-log-dev.bat` 报 not recognized | 脚本在 `tools/` 下; 用 `./tools/run-log-dev.bat` |
| 被 tail 的文件删不掉/改不了名 | 常态不是缺陷: app 持有它 (共享区无 delete); 造受阻用 F4 的 `icacls /deny` 拒绝读 |

## 5. 实机缺陷记录表

| 日期 | 场景 | 现象 | 处置 |
|---|---|---|---|
| — | — | — | — |

## 6. 素材/工具再生成与来源

- 素材由仓内 `genlog` 生成 (确定性); 参数见 §1。
- `logfeed.py` 在 `tools/` (仓库内, 零依赖); `logfeed.bat` 为拖放入口 (纯 ASCII)。
- 本手册与两份 todo 的人工验收单互为索引; 判据争议以 spec 原文为准。
