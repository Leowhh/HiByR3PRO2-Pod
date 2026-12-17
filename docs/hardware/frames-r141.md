# r141 H · 播放中的滑动验收

[文档目录](../README.md) · [看板](../DEV-BOARD.md) · [r140 显示实验](hgl-r140.md) · [数据采集](../guides/device.md)

**55 fps 逐帧要求仍未完全通过。** 完整三轮的 2,111 个间隔全部达标。合并同构建先前仍在播放的有效手势后，2,490 个间隔中有一次超限，出现在音乐列表。两组数字有重叠，不能相加。

## 测了什么

- 2026-12-17，R3 Pro II，1.0.0.141 H。实测程序 SHA-256 为 `346680137ab5a29df159154f6c7a5652dbde599b4031688f0329fff64f841114`。迁移后重编文件与此哈希不同，以下数字仅适用于当时运行的程序。
- H 使用 CPU 直接绘制后台页和同步 `FBIOPAN_DISPLAY`，按驱动 `yoffset` 确定后台页。桌面与列表复用缓存，UI 使用普通调度，未启用 HGL DMA 或 F/G 实验的实时调度。
- [首次有效段](../measurements/r141-h1-active.csv) 覆盖 6 次桌面翻页与 1 次列表滑动。随后拔出耳机导致自动暂停，停播后的操作全部排除。
- [完整三轮](../measurements/r141-h2.csv) 使用 4.4 mm 平衡口、本地 44.1 kHz / 24 bit FLAC、音量 4、EQ 关闭、曲库 4,628 首。40 个连续动作，2,582 帧原始记录无丢弃，播放计数推进，日志未见欠载或写入恢复。

## 合并有效手势

| 场景 | 动作 | 间隔 | P99（ms） | 最慢（ms） | 超限 | 完整三轮最慢（ms） |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 桌面翻页 | 24 | 1,310 | 16.292 | 17.605 | 0 | 17.235 |
| 音乐列表 | 11 | 562 | 16.320 | 18.272 | 1 | 17.492 |
| 侧滑返回桌面或取消 | 6 | 324 | 17.576 | 18.179 | 0 | 18.179 |
| 专辑详情返回或取消 | 6 | 294 | 16.271 | 16.331 | 0 | 16.331 |

按连续手势内相邻同步翻页返回的时间差计算，`us × 55 > 1,000,000` 即超限。首次列表第 502 帧为 18,272 µs，折合 54.729 fps，绘制耗时 2,727 µs，翻页阶段 14,682 µs。完整三轮最慢的返回帧距离上限仅 2.82 µs。

## 从仓库根目录复算

```sh
python3 - <<'PY'
import csv
from pathlib import Path

total = failed = 0
for path in sorted(Path("docs/measurements").glob("r141-*.csv")):
    with path.open(encoding="utf-8", newline="") as f:
        rows = list(csv.DictReader(f))
    bad = [(r["action"], r["seq"], r["us"]) for r in rows
           if int(r["us"]) * 55 > 1_000_000]
    print(path.name, len(rows), bad)
    total += len(rows)
    failed += len(bad)
assert total > 0
print("intervals", total, "over", failed)
raise SystemExit(1 if failed else 0)
PY
```

本版预期输出 `intervals 2490 over 1` 并返回 1。CSV 保留有效手势内的间隔，未附带完整进程日志。采集文件可能从启动起累计，合并前应按同次启动和帧序号去重。

## 边界与下一步

连续滑动不含导航点按。完整三轮从按下到首帧最长 28.965 ms。驱动返回只能作为显示时延的代理，无法测到面板发光时刻。下一轮应对照帧中断、实际页号与线程唤醒时刻，并分别补测高采样率、蓝牙、EQ、切歌和长时间播放。
