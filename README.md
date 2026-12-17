# R3 Pro II · 自研音乐播放器

为海贝 R3 Pro II 开发的本地音乐播放器。Rust 应用直接绘制 480 × 720 的 RGB565 屏幕，通过 evdev 接收触摸与按键，在后台解码并输出音频。网页原型用来试交互，原生预览用来检查真实布局，硬件行为以真机记录为准。

[打开交互原型](docs/prototype/index.html) · [开发与编译](docs/guides/development.md) · [真机调试](docs/guides/device.md) · [开发看板](docs/DEV-BOARD.md) · [文档目录](docs/README.md)

**只在 [`r3rust/player`](r3rust/player/) 开发播放器。** 当前基线为 r141 H，Cargo 版本 `1.0.0+141`，设备显示 `1.0.0.141`。`r3rust/out/` 存放本地构建产物与历史证据。请勿从中复制出新的开发目录。

## 先体验原型

下载仓库后双击 `docs/prototype/index.html` 即可离线体验。在代码托管网站上点击 HTML 通常会看到源码。要直接打开某个页面，在仓库根目录运行以下命令，保持终端开启。

```sh
python3 -m http.server 8765 --bind 127.0.0.1 --directory docs/prototype
```

[主屏](http://127.0.0.1:8765/?page=home) · [全部应用](http://127.0.0.1:8765/?page=apps) · [文件管理](http://127.0.0.1:8765/?page=fileManager) · [播放设置](http://127.0.0.1:8765/?page=playPrefs) · [关于本机](http://127.0.0.1:8765/?page=about)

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
| 生成真机程序 | [编译指南](docs/guides/development.md) 用 Docker 交叉编译，产物是 `r3rust/out/r3player` |
| 查 ADB、日志或启动回退 | [真机调试](docs/guides/device.md) 从只读检查开始 |
| 评估流畅度 | [r141 播放中逐帧验收](docs/hardware/frames-r141.md) 包含原始间隔与复算命令 |

## 仓库结构

| 目录 | 用途 |
| --- | --- |
| [r3rust/](r3rust/) | `player/` 为唯一播放器源码，`vendor/` 存放本地依赖，`hello/` 验证工具链，`tools/` 辅助调试 |
| [r3tool/](r3tool/) | MIPS 交叉工具链、显示和输入探针 |
| [r3dev/](r3dev/) | 开发固件打包、启动包装与 SD 卡钩子。普通 UI 开发无需刷机 |
| [firmware/](firmware/) | 原厂配置、OTA 描述与分析工具。完整固件镜像需另备 |
| [r3player/](r3player/) | 早期 C 硬件验证程序，仅输出测试音 |
| [docs/](docs/README.md) | 指南、原型、实测数据、历史需求和 QA |

## 当前验证范围

r141 H 使用 CPU 直绘和同步双缓冲。边播 FLAC 边滑动的完整三轮没有超时，合并同一构建的全部有效播放样本后，共 2,490 个间隔，其中音乐列表有 **1 个**间隔超过 55 fps 的单帧预算。硬性指标仍待验收。详见[测试条件和边界](docs/hardware/frames-r141.md)。

设备开发环境允许启动自定义程序。连接自己的开发机，使用可信存储卡，先备份再切换程序。请保留 ADB 启动链。
