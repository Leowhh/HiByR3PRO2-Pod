---
name: r3-device-perf-ab
description: Run R3 real-device r3player performance A/B, validate rounds, summarize AC-5 metrics, and restore state. Use for search, playback, rendering, memory, or allocation tests. Not for host-only benchmarks.
---

# R3 真机性能 A/B

在同一台 R3 PRO II、同一真实曲库和同一操作脚本上比较 r3player。编译通过、宿主 benchmark、单次最好帧和诊断计时都不能替代真机结论。

## 开始前

1. 遵守任务当前的设备边界：串行操作，不连接 Wi-Fi/蓝牙、不配对、不关机、不物理拔卡，不写真实曲库。
2. 读取 `r3rust/tmp/qa/invoke.ps1` 的当前参数；默认 QA 证据目录可能按日期变化，不要硬编码旧日期。
3. 确认 adb 路径和单设备：当前通常为 `C:\Program Files (x86)\pcsuite\adb_41\adb.exe`。
4. 确认 `state.txt`、`ui.conf`、`library.txt` 及其他会被改动的配置已有备份，并记录 MD5。优先复用 `/usr/data/r3dev/qa-original/`，但必须核对内容。
5. 记录基线/候选的 MD5、SHA-256、源码 diff 和归档路径。候选构建后若又改源码，必须重新构建、归档和记录 hash。
6. 每轮开始前确认没有残留 r3player 实例。不得无差别 `killall r3player`；需要清理时先枚举 PID，只终止本轮 QA 的进程。

## 执行

1. 复用已验收场景的原始脚本、`-Settle`、`-StateSrc`、采样间隔和 QA 根目录。不要把新增的清除、二次查询、额外滚动或更长等待混入旧基线。
2. 性能轮使用 `-Prof`，禁止 `-Dump`；截图只在独立功能轮采集。`-AllocLog` 和逐次诊断输出可能改变时序，只能用于机制剖析，不能与无诊断性能轮混算。
3. 同一场景至少 3 个有效轮次；基线/候选交替执行，避免温度、adbd 或后台状态造成系统性偏差。
4. 每轮核对：
   - `identity.txt` 的 `/proc/<pid>/exe` 和 MD5；
   - `player.log` 有有效帧，无 panic、underrun、OOM；
   - search 的 `state.txt` 中 `sh=` 与预期查询完全一致；中文候选误上屏、空 `sh` 或错误字母串均为无效轮；
   - playback 至少一次 `audio: start rc=0`，且进度继续；
   - 没有双实例、残留进程或过低的启动前 MemAvailable。
5. 无效轮次保留原始目录，记录排除原因，不得删除或用其他轮次顶替。补跑新轮次，并在汇总中显式列出有效 run 名称。
6. 设备异常、adb 断连或命令超时先保留现场；不要并行重跑多个设备操作。

## 汇总

使用随附脚本，避免把帧时间戳当成 `dur`：

```powershell
python .trae/skills/r3-device-perf-ab/scripts/ac5_summary.py `
  --runs-root <QA运行目录> `
  --baseline <至少3个有效基线run> `
  --candidate <至少3个有效候选run> `
  --baseline-md5 <MD5> --candidate-md5 <MD5> `
  --output <指标JSON路径>
```

按场景追加 `--expected-query dzq` 或 `--require-audio`。脚本使用：

- 全路由 `frame ... dur <ms>`，取第二个数字；
- 每轮线性 p95，再对各轮中位数/p95/最大值取轮次中位数；
- 每轮 RSS/VmData 峰值、MemAvailable 最低值，再取轮次中位数；
- 明确的有效 run 列表，不自动把失败轮计入结论。

注意：`perf-metrics.ps1` 的 `draw_mean` 实际是逐帧耗时中位数，不是算术平均。AC-5 要求至少两项热点的中位耗时或峰值内存改善 ≥15%，或预先接受的响应预算；其他场景中位回退 ≤5%、p95 ≤10%。TR-12.1 另有 RSS 降低 ≥3MB 或消除明确周期性分配尖峰的资源条款，必须与 AC-5 分开判定。

诊断阶段记录每次大分配的大小、线程和阶段，但不能把 `R3_LIBPROF` 等内部计时直接当成 OK 到首帧的端到端延迟。

## 收尾

1. 对最终候选重跑必要的等价性测试、交叉编译和 `git diff --check`。
2. 归档最终二进制、hash、diff、原始日志、有效/无效轮说明和 JSON 汇总。
3. 恢复 `state.txt`、`ui.conf`、`library.txt` 等被修改的配置；先停止对应 QA PID，避免运行中的播放器再次写回状态。
4. 恢复正式路径的基线或用户指定版本，启动一次并核对唯一进程、`/proc/<pid>/exe`、MD5 和配置哈希。若 `-Version baseline` 启动的是 `qa/baseline/r3player`，还需用 `-Version candidate` 验证正式路径。
5. 报告必须列出绝对值、变化百分比、样本轮次、无效轮、未覆盖项和残余风险；不得把单次最好值、宿主 benchmark 或机制命中数当成验收结果。
6. 不主动 commit/push，不主动执行 AOCI maintain，除非用户另行明确要求。
