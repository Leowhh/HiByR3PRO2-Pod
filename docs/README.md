# 文档导航

[项目首页](../README.md) · [开发看板](DEV-BOARD.md) · [交互原型](prototype/index.html)

## 从任务开始

| 场景 | 建议阅读顺序 |
| --- | --- |
| 初次接手 | [运行原型](../README.md#先体验原型) → [测试与预览](guides/development.md) → [调试设备](guides/device.md) |
| 修改硬件相关设置 | [r140 驱动核查](hardware/drivers-r140.md) 中查 F01–F31 → [开发看板](DEV-BOARD.md) 确认后续进度 → 到对应版本源码核实 |
| 排查掉帧 | [r144 解锁长帧修复](hardware/frames-r144.md) → [r142 统一 60 fps](hardware/frames-r142.md) → [r141 播放中验收](hardware/frames-r141.md) → [r140 HGL 对照](hardware/hgl-r140.md) → [逐帧数据](measurements/) |
| 追溯旧功能 | [早期需求](archive/requirements.md) → [迭代记录](archive/sprints.md) → [2026-12-11 批次 QA](archive/qa-20261211.md) |

## 如何判断一项功能是否可用

网页演示设计目标。历史需求里的 FR 编号、硬件报告的 F 编号和 QA 的 DEF 编号分别用于追踪需求、驱动场景和缺陷。查现状时，先核对版本和实测条件，再看对应代码。举例来说，r140 验证过 HGL 的矩形复制，r141 播放器仍采用 CPU 直绘。

## 维护约定

- 日常操作写入 `guides/`。以仓库根目录为起点，说明环境、预期输出和对设备的影响。
- 新的实测报告放在 `hardware/`，写明版本、二进制指纹、外设、复现步骤、失败样本和未覆盖范围。可公开复核的数据放在 `measurements/`，去掉个人曲库路径及设备标识。
- [开发看板](DEV-BOARD.md) 只更新当前状态，旧报告保留当时结论。`archive/` 中的命令和路径可能已经失效。
- `prototype/index.html` 是 rev6 的自包含导出件。更新原型时替换该文件，检查首页和各个直达链接。
