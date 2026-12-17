# r144 · 解锁长帧修复与交互帧 60 fps 验收

[文档目录](../README.md) · [看板](../DEV-BOARD.md) · [r142 首次统一口径](frames-r142.md) · [数据采集](../guides/device.md)

**口径：所有交互帧的相邻同步翻页间隔 ≤ 16.667 ms（60 fps），且不允许 2× 面板周期漏帧。** 本轮修掉了解锁瞬间的 81 ms 长帧，桌面翻页首次做到零超限。

## 81 ms 长帧的根因

解锁动画结束、`lock` 归零后的第一帧要整层重建桌面，耗时 68–71 ms。重建的真正触发条件是**缺字形**，不是布局变化、也不是内存不足：

`Deck::frame` 的三级缓存（[pager.rs](../../r3rust/player/src/shell/apps/pager.rs#L573-L610)）是：

| 级 | 条件 | 成本 |
| --- | --- | --- |
| 直接用缓存 | 签名一致且无待补字形 | 一次合成 |
| 只重画卡片与文字 | 签名变化但布局不变 | 数毫秒 |
| 整层重建 | 布局变化、无签名、或**有字形未就绪** | 40–80 ms |

开机恢复的上次曲目名/艺术家要先异步栅格化字形，期间 `f.used_placeholder()` 为真、`retry_text=true`。这个标志同时被拿来挡“直接合成”和“只重画文字”两级，于是落到整层重建；解锁那一帧正好撞上，占了四个扫描周期。

修复：把 `retry_text` 从“只重画卡片与文字”这一级的条件里去掉。缺字形本来只需要重画文字和卡片，布局没变就不该重排整层。`R3_PROF` 下新增 `prof deck rebuild key_none/layout_same/refresh_none/retry_text/retry_fields`，可以直接看出触发原因。

## 结果

- 2026-12-17，R3 Pro II，1.0.0.144。实测程序 SHA-256 `411e94aca89e44df95f42a993dc405df505fc3dcd8025bcd7ff36bf65432211d`，MD5 `962c35e2022051634c788a2e11d439b8`。
- 条件与 r142 相同：重启设备、等曲库就绪、脚本注入 evdev 完成解锁与 20 次连续拖拽，只统计手势内相邻帧。

| 场景 | 间隔 | P50（ms） | P95（ms） | 最慢（ms） | 超限 |
| --- | ---: | ---: | ---: | ---: | ---: |
| 桌面翻页（含解锁） | 630 | 16.235 | 16.267 | 16.441 | 0 |
| 曲库连续滑动 | 617 | 16.234 | 16.265 | 17.039 | 2 |

- 桌面场景从 r142 的 2 个超限（81.2 ms、48.7 ms）降到 0，最慢帧 16.441 ms，绘制最慢 7.2 ms。
- 曲库两处超限为第 347、365 帧，16.867 ms 与 17.039 ms：翻页等待 14.2–14.6 ms，绘制 2.0–2.5 ms，是相位重新对齐时 0.2–0.4 ms 的滑移，不是整周期漏帧。

## 从仓库根目录复算

```sh
python3 - <<'PY'
import csv
from pathlib import Path

total = failed = 0
for path in sorted(Path("docs/measurements").glob("r144-*.csv")):
    with path.open(encoding="utf-8", newline="") as f:
        rows = list(csv.DictReader(f))
    bad = [(r["action"], r["seq"], r["us"]) for r in rows if int(r["us"]) > 16667]
    print(path.name, len(rows), bad)
    total += len(rows)
    failed += len(bad)
print("intervals", total, "over", failed)
raise SystemExit(1 if failed else 0)
PY
```

本版预期输出 `intervals 1247 over 2`。汇总统计可直接用 `qa-auto-collect.py --analyze <raw.csv> <route_code>` 复算：

```sh
python3 r3rust/tmp/qa/qa-auto-collect.py --analyze <原始逐帧.csv> 0
python3 r3rust/tmp/qa/qa-auto-collect.py --analyze <原始逐帧.csv> 1
```

## 仍未覆盖

- 桌面在“布局真的变化”时仍会整层重建，40–80 ms。这条路径现在只在切歌改变日期行、切换壁纸、改布局时触发，属于内容变化而非节拍问题；若也要压到一帧内，需要把桌面图层拆成按卡片分块缓存。
- 曲库那两处 0.2–0.4 ms 滑移需要对照面板中断与线程唤醒时刻；驱动返回只能作为显示时延的代理。
- 未覆盖：侧滑返回、专辑详情、搜索输入、设置页与抽屉滚动、蓝牙/EQ/切歌、长时间播放。
