# R3 Pro II · 自研音乐播放器

为海贝 R3 Pro II 开发的本地音乐播放器。Rust 应用在 480 × 720 的 XRGB8888 帧缓冲上绘制，屏幕以 RGB666 输出，通过 evdev 接收触摸与按键，在后台解码并输出音频。网页原型用来试交互，原生预览用来检查真实布局，硬件行为以真机记录为准。

[项目目录与代码导览](docs/guides/code-map.md) · [运行交互原型](#先体验原型) · [开发与编译](docs/guides/development.md) · [真机调试](docs/guides/device.md) · [开发看板](docs/DEV-BOARD.md) · [文档目录](docs/README.md)

**只在 [`r3rust/player`](r3rust/player/) 开发播放器。** 当前开发机运行 [LYRA OS r147 单系统](docs/hardware/display-r147.md)，Cargo 版本 `1.0.0+147`，设备显示 `1.0.0.147`。`r3rust/out/` 存放本地构建产物与历史证据。请勿从中复制出新的开发目录。

## 先体验原型

当前[交互原型](docs/prototype/)使用 React 和 TypeScript。[index.html](docs/prototype/index.html) 由 Vite 加载，直接双击无法启动。安装 Node.js 和 npm 后，从仓库根目录运行以下命令。首次使用或依赖变化时需要运行 `npm install`。

```sh
cd docs/prototype
npm install
npm run dev
```

打开终端显示的地址。使用默认端口时，可以直达[主屏](http://localhost:5199/?page=home) · [全部应用](http://localhost:5199/?page=apps) · [最近应用](http://localhost:5199/?page=switcher) · [文件管理](http://localhost:5199/?page=fileManager) · [播放设置](http://localhost:5199/?page=playPrefs) · [关于本机](http://localhost:5199/?page=about)。

从主屏中间上滑打开全部应用，也可以用「功能导航」跳页。点击「导入音乐」选择本地文件，或切到 iPod 模式试转轮。网页使用 320 × 480 的设计画布，模拟 OTG 与系统设置，无法验证真机驱动、音质和帧率。按 Ctrl+C 停止服务。

## 第一次开发

以下命令从仓库根目录执行。准备 Linux、Rust、C 编译工具和 ALSA 开发库，将中文字体放在 `r3rust/out/preview-font.ttf`。macOS 和 Windows 也可以使用[容器步骤](docs/guides/development.md)。

```sh
cd r3rust/player
R3_FONT=../out/preview-font.ttf R3_UX_GLYPH_ASYNC=0 cargo test --locked --bin r3player -- --test-threads=1
```

| 想做什么 | 下一步 |
| --- | --- |
| 改主屏、音乐库、播放面板或设置 | 从 [应用模块](r3rust/player/src/shell/apps/) 找页面，用 [render](r3rust/player/src/bin/render.rs) 输出 PPM 预览 |
| 调整音频、切歌或倍速 | 先看 [播放服务](r3rust/player/src/playback.rs)、[解码输出](r3rust/player/src/audio.rs) 和 [变速处理](r3rust/player/src/rate.rs) |
| 生成真机程序 | [编译指南](docs/guides/development.md) 用 Docker 交叉编译，产物是 `r3rust/out/rgb666/r3player666` |
| 查 ADB、日志或更新程序 | [真机调试](docs/guides/device.md) 从只读检查开始 |
| 评估流畅度 | [r141 播放中逐帧验收](docs/hardware/frames-r141.md) 包含原始间隔与复算命令 |

## 仓库结构

| 目录 | 用途 |
| --- | --- |
| [r3rust/](r3rust/) | `player/` 为唯一播放器源码，`vendor/` 存放本地依赖，`hello/` 验证工具链，`tools/` 辅助调试 |
| [r3tool/](r3tool/) | MIPS 交叉工具链、显示和输入探针 |
| [r3dev/](r3dev/) | `display/` 提供单系统打包与 ADB 部署。普通 UI 开发无需刷机 |
| [firmware/](firmware/) | 原厂配置、OTA 描述与分析工具。完整固件镜像需另备 |
| [r3player/](r3player/) | 早期 C 硬件验证程序，仅输出测试音 |
| [docs/](docs/README.md) | 指南、原型、实测数据、历史需求和 QA |
| [website/](website/README.md) | LYRA OS 官网、功能介绍、按机型下载及安装与还原指南 |

## 验证范围

r147 已验证单系统升级、首帧、心跳和 ADB 部署。见[实机记录](docs/hardware/display-r147.md)。以下为早期性能基线。

r141 H 使用 CPU 直绘和同步双缓冲。边播 FLAC 边滑动的完整三轮没有超时，合并同一构建的全部有效播放样本后，共 2,490 个间隔，其中音乐列表有 **1 个**间隔超过 55 fps 的单帧预算。硬性指标仍待验收。详见[测试条件和边界](docs/hardware/frames-r141.md)。

设备开发环境允许启动自定义程序。连接自己的开发机，使用可信存储卡，先备份再切换程序。请保留 ADB 启动链。
