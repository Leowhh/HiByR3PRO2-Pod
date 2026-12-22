# 文档导航

[项目首页](../README.md) · [开发看板](DEV-BOARD.md) · [交互原型](../README.md#先体验原型)

## 从任务开始

| 场景 | 建议阅读顺序 |
| --- | --- |
| 初次接手 | [项目目录与代码导览](guides/code-map.md) → [运行原型](../README.md#先体验原型) → [测试与预览](guides/development.md) → [调试设备](guides/device.md) |
| 开展当前版本开发 | [r148 开发计划](r148.md) → [开发看板](DEV-BOARD.md) → [r147 实现、实测与验收标准](r147.md) |
| 安排后续优化 | [r150 开发计划与待验收项目](r150.md) |
| 修改硬件相关设置 | [r140 驱动核查](hardware/drivers-r140.md) 中查 F01–F31 → [开发看板](DEV-BOARD.md) 确认后续进度 → 到对应版本源码核实 |
| 排查高采样率断音 | [r146 音频目标、数字验证与播放中逐帧记录](hardware/audio-r146.md) |
| 排查掉帧 | [r144 解锁长帧修复](hardware/frames-r144.md) → [r142 统一 60 fps](hardware/frames-r142.md) → [r141 播放中验收](hardware/frames-r141.md) → [r140 HGL 对照](hardware/hgl-r140.md) → [逐帧数据](measurements/) |
| 追溯旧功能 | [早期需求](archive/requirements.md) → [迭代记录](archive/sprints.md) → [2026-12-11 批次 QA](archive/qa-20261211.md) |

## 如何判断一项功能是否可用

网页演示设计目标。历史需求里的 FR 编号、硬件报告的 F 编号和 QA 的 DEF 编号分别用于追踪需求、驱动场景和缺陷。查现状时，先核对版本和实测条件，再看对应代码。举例来说，r140 验证过 HGL 的矩形复制，r141 播放器仍采用 CPU 直绘。

## 维护约定

- 日常操作写入 `guides/`。以仓库根目录为起点，说明环境、预期输出和对设备的影响。
- 新的实测报告放在 `hardware/`，写明版本、二进制指纹、外设、复现步骤、失败样本和未覆盖范围。可公开复核的数据放在 `measurements/`，去掉个人曲库路径及设备标识。
- [开发看板](DEV-BOARD.md) 只更新当前状态，旧报告保留当时结论。`archive/` 中的命令和路径可能已经失效。
- `prototype/` 是 Vite + React + TypeScript 工程。`src/App.tsx` 负责机身外壳，`src/engine/` 按职责拆分交互引擎（页面、覆盖层、手势、音频、设备模拟），`src/styles/` 与 `src/assets/` 存放从原单文件剥离的样式和图像。`engine.manifest.json` 决定引擎模块的执行顺序。所有指针手势由 `engine/core/gestures.ts` 仲裁，扩展模块通过 `gesture` / `gestureMove` / `gestureEnd` 事件接管；iOS 式底部上滑回主屏与堆叠后台在 `engine/ui/app-switcher.ts`，运动曲线与时长 token 在 `engine/core/dom.ts` 的 `curves` / `durations`。运行 `npm install && npm run dev` 预览，`npm run smoke` 做启动冒烟，`legacy/index.html` 保留拆分前的自包含原文件用于视觉对照。
