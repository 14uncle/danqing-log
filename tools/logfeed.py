#!/usr/bin/env python3
"""给 LogLens 正在打开的文件持续追加日志行 —— live-tail 人工验收喂料工具。

用法:
    python tools/logfeed.py <目标文件> [选项]

选项:
    --interval 0.25    每拍间隔秒 (默认 0.25 = 对齐 app 的 250ms 增长轮询)
    --lines 1          每拍追加行数
    --count 0          拍数 (0 = 无限, Ctrl+C 停止)
    --format log       行格式: log = "YYYY-MM-DD HH:MM:SS LEVEL msg";
                       iso = "YYYY-MM-DDTHH:MM:SS.mmmZ LEVEL msg" (合并时间线的
                       .log 源解析要求 ISO —— 合并活日志喂料用它);
                       jsonl = {"ts": "...", "level": "...", "msg": "..."} (表格模式可跟)
    --rotate-every 0   每追加 N 行把目标改名为 "<目标>.1" 并新起空文件
                       (logrotate 形态, 验「轮转不断跟」; 0 = 不轮转)
    --seed 0           随机种子 (0 = 不固定; 非 0 可复现)

行为要点:
    - 每行写入后立即 flush —— LogLens 的 250ms stat 轮询马上可见
    - 级别混入: 每 ~20 拍一条 WARN / ~60 拍一条 ERROR / ~300 拍一条 FATAL,
      其余 INFO/DEBUG 轮换 (直方图与级别过滤在跟随中可观测)
    - 目标文件不存在会自动创建 (配合「打开空文件看它长起来」的场景)
    - Ctrl+C 退出并打印已追加行数

典型验收用法 (对应 tasks/todo-live-tail-follow.md 人工验收单):
    验收 1/2/3:  python tools/logfeed.py live-test.log
                 打开 live-test.log 零操作看视口钉最新; 上滚读, 回底重钉
    验收 8:      python tools/logfeed.py live-test.log --rotate-every 50 --interval 1
"""
import argparse
import json
import os
import random
import sys
import time
from datetime import datetime

# 真实感消息池 (纯 ASCII, 避免控制台编码干扰)
MSGS_INFO = [
    "request GET /api/orders 200 12ms",
    "request GET /api/users/42 200 8ms",
    "user login ok uid=1001",
    "order 1001 created amount=59.00",
    "payment callback received tx=tx_88231",
    "cache warmup done entries=1024",
    "db pool active=4 idle=12",
    "heartbeat ok peers=3",
    "config reload done version=7",
    "export job finished rows=1200",
]
MSGS_DEBUG = [
    "sql prepare stmt_01 took 0.3ms",
    "queue depth=17 drain=500/s",
    "gc cycle done pause=1.2ms",
    "layout pass rows=48 dirty=3",
    "stat poll size=1048576 mtime=now",
]
MSGS_WARN = [
    "slow request GET /api/report 812ms (>500ms)",
    "db pool saturated, waiting 30ms",
    "retry 1/3 for payment tx=tx_88231",
    "disk usage 71% on /data",
]
MSGS_ERROR = [
    "payment gateway timeout tx=tx_88232, retry scheduled",
    "request POST /api/pay 502 upstream reset",
    "order 1002 commit failed deadlock detected",
]
MSGS_FATAL = [
    "worker panic recovered, job re-queued",
    "replica lag 32s exceeds threshold",
]


def make_line(fmt: str, tick: int, rng: random.Random) -> str:
    """一拍一行的等级选择与格式化。"""
    # 混入节奏: 300 取模 FATAL, 60 ERROR, 20 WARN, 之外 INFO/DEBUG 轮换
    if tick % 300 == 0 and tick > 0:
        level, msg = "FATAL", rng.choice(MSGS_FATAL)
    elif tick % 60 == 0 and tick > 0:
        level, msg = "ERROR", rng.choice(MSGS_ERROR)
    elif tick % 20 == 0 and tick > 0:
        level, msg = "WARN", rng.choice(MSGS_WARN)
    elif tick % 3 == 0:
        level, msg = "DEBUG", rng.choice(MSGS_DEBUG)
    else:
        level, msg = "INFO", rng.choice(MSGS_INFO)
    ts = datetime.now().strftime("%Y-%m-%d %H:%M:%S.%f")[:23]
    if fmt == "jsonl":
        return json.dumps({"ts": ts, "level": level, "msg": msg}, ensure_ascii=False)
    if fmt == "iso":
        # 本地时钟以 UTC 标记 (测试用; 只需保证晚于底料的过去时间戳)
        return f"{ts.replace(' ', 'T')}Z {level} {msg}"
    return f"{ts} {level} {msg}"


def main() -> int:
    ap = argparse.ArgumentParser(
        description="Append synthetic log lines to a file for LogLens live-tail testing."
    )
    ap.add_argument("target", help="目标文件 (不存在则创建)")
    ap.add_argument("--interval", type=float, default=0.25, help="每拍间隔秒 (默认 0.25)")
    ap.add_argument("--lines", type=int, default=1, help="每拍追加行数 (默认 1)")
    ap.add_argument("--count", type=int, default=0, help="拍数, 0 = 无限")
    ap.add_argument("--format", choices=["log", "iso", "jsonl"], default="log", help="行格式")
    ap.add_argument("--rotate-every", type=int, default=0, help="每 N 行轮转一次, 0 = 不轮转")
    ap.add_argument("--seed", type=int, default=0, help="随机种子, 0 = 不固定")
    args = ap.parse_args()

    rng = random.Random(args.seed if args.seed else None)

    # 开局横幅: 打印**绝对路径** + 是否存在 —— 喂错文件 (相对路径/串线) 一眼可见。
    # 必须与 app 里打开的是同一个文件, 否则界面不会动。
    abspath = os.path.abspath(args.target)
    print(
        f"-- target: {abspath} ({'exists' if os.path.exists(abspath) else 'creating'})",
        flush=True,
    )

    def open_target():
        # 行缓冲 + 追加模式: 每行落盘即 flush, 外部 stat 立刻可见
        try:
            return open(args.target, "a", encoding="utf-8", newline="\n", buffering=1)
        except FileNotFoundError:
            parent = os.path.dirname(abspath) or "."
            print(f"-- ERROR: 父目录不存在: {parent}", file=sys.stderr, flush=True)
            print(
                "-- 路径拼错? 注意 `...` 不是通配符 (PowerShell/cmd 里是字面目录名); "
                "请整段复制完整路径 (相对仓根如 ../release-archives/log/demo/live-1k.log)",
                file=sys.stderr,
                flush=True,
            )
            raise SystemExit(2)

    f = open_target()
    written = 0
    tick = 0
    try:
        while args.count == 0 or tick < args.count:
            tick += 1
            for _ in range(max(1, args.lines)):
                line = make_line(args.format, tick, rng)
                f.write(line + "\n")
                written += 1
                print(line, flush=True)
                if args.rotate_every > 0 and written % args.rotate_every == 0:
                    # logrotate 形态: 旧内容改名归档, 目标位新起空文件
                    f.close()
                    backup = args.target + ".1"
                    os.replace(args.target, backup)
                    f = open_target()
                    print(f"-- rotated -> {backup} (no more content on {args.target})", flush=True)
            time.sleep(max(0.0, args.interval))
    except KeyboardInterrupt:
        pass
    finally:
        f.close()
    print(f"-- done: appended {written} lines to {args.target}", flush=True)
    return 0


if __name__ == "__main__":
    sys.exit(main())
