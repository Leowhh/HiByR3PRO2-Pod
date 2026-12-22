# LYRA OS r147 · 项目目录与代码导览

[目录速查](#根目录里有什么) · [按功能找文件](#按屏幕上的功能找文件) · [跟着操作读代码](#跟着三个操作读代码) · [对照网页原型](#网页原型和真机如何对应) · [编译与更新](#源码怎样变成设备上的程序)

**想看真机上的某个页面，先打开 [`r3rust/player/src/shell/apps/`](../../r3rust/player/src/shell/apps/)**。桌面、音乐、正在播放和设置都在同一个 Rust 程序里。每个应用管自己的画面和手势，`Shell` 管应用之间的切换和共享数据，播放服务在单独的线程里工作。

第一次读代码可以从一个动作开始。打开 [音乐列表](../../r3rust/player/src/shell/apps/library/draw.rs) 搜 `draw_songs`，看看一行歌怎么画。再打开 [点击处理](../../r3rust/player/src/shell/apps/library/gesture.rs) 搜 `LibHit::Song`，看看点这一行会做什么。

## 根目录里有什么

| 位置 | 存放什么 | 什么时候看 |
| --- | --- | --- |
| [r3rust/player/](../../r3rust/player/) | 当前真机播放器。界面、曲库、音频和设备控制都从这里编译 | 改真机功能 |
| [docs/prototype/](../prototype/) | React + TypeScript 网页原型，使用 320 × 480 的逻辑画布 | 试手势、排版、动效，或和真机对照 |
| [r3dev/](../../r3dev/) | 系统启动、程序守护、ADB 更新、整包构建与升级演练 | 查设备如何启动、更新 |
| [firmware/](../../firmware/) | 海贝原厂 1.6 的烧写配置、升级文件和分析工具。完整镜像需在本地另备 | 查原厂系统或重建固件 |
| [r3tool/](../../r3tool/) 和 [r3player/](../../r3player/) | 前者提供 MIPS 交叉工具链及屏幕、输入探针。后者是早期 C 验证程序，播放 440 Hz 测试音 | 查早期硬件实验。现在的播放器入口是 Rust 的 `main.rs` |
| [website/](../../website/README.md) | 官网、功能介绍和下载指南。[releases.js](../../website/releases.js) 登记机型和固件，[prepare.mjs](../../website/prepare.mjs) 核验并准备下载文件 | 更新官网或发布内容 |
| [docs/](../README.md) | [开发看板](../DEV-BOARD.md)、[r147 计划与验收](../r147.md)、[硬件记录](../hardware/)、[逐帧与内存数据](../measurements/)、[历史资料](../archive/) | 查某项功能做到了哪一步、数据怎么测出来的 |

`AGENTS.md`、`aoci*.txt` 和 `.aoci/` 用于仓库索引维护。`.trae/` 留有开发计划与测试规范，`.screenshots/` 存本地截图。阅读播放器时可以先跳过这些文件。

## 真机从开机到画出一帧

1. 系统调用 [player-entry.sh](../../r3dev/display/player-entry.sh)，先启用 ADB，再由 [lyra-display](../../r3dev/display/lyra-display) 选择播放器。[守护脚本](../../r3dev/player-supervisor.sh)启动程序并检查界面心跳。
2. [main.rs](../../r3rust/player/src/main.rs) 通过 [lib.rs](../../r3rust/player/src/lib.rs) 调用 [runtime](../../r3rust/player/src/runtime/mod.rs)。[事件循环](../../r3rust/player/src/runtime/event_loop.rs) 先调用 [storage.rs](../../r3rust/player/src/services/storage.rs) 检查[用户目录版本和备份](device.md#用户数据与恢复)，再加载偏好、启动显示和播放服务。[startup.rs](../../r3rust/player/src/runtime/startup.rs) 画出 LYRA OS 字标和型号。随后主循环持续处理触摸、播放进度、扫描结果和刷新请求。
3. [touch.rs](../../r3rust/player/src/platform/touch.rs) 把触摸设备上报的数据整理成按下、移动、抬起或取消。[gestures.rs](../../r3rust/player/src/shell/gestures.rs) 决定把动作交给当前页面、系统面板还是任务切换器。
4. [Shell::draw_frame](../../r3rust/player/src/shell/drawing.rs) 组合当前页面和系统控件。[canvas.rs](../../r3rust/player/src/graphics/canvas.rs) 把它们绘制到 480 × 720 的内存画布，主循环再切换屏幕显示的那一页。代码里的 XRGB8888 是内存像素格式，RGB666 是面板输出格式。

### 真机播放器的分层

以下路径相对 [r3rust/player/](../../r3rust/player/)。

| 目录 | 到这里查什么 |
| --- | --- |
| [src/runtime/](../../r3rust/player/src/runtime/) | 启动、输入与显示循环、后台任务、诊断和休眠交接 |
| [src/platform/](../../r3rust/player/src/platform/) 与 [src/system/](../../r3rust/player/src/system/) | 前者接触摸、屏幕、DAC 和蓝牙设备，后者管挂载、电源、时钟、待机与心跳 |
| [src/graphics/](../../r3rust/player/src/graphics/) | 像素合成、窗口缩放、字形、主题和惯性计算 |
| [src/shell/](../../r3rust/player/src/shell/) 与 [apps/](../../r3rust/player/src/shell/apps/) | 外壳处理应用生命周期、手势、系统控件和快照。各应用负责页面状态与绘制 |
| [src/services/](../../r3rust/player/src/services/) | 播放命令、曲库扫描与检索、封面缓存、歌词与标签、歌单、偏好与异步写盘 |
| [src/audio/](../../r3rust/player/src/audio/) | 解码、变速与均衡、有线和无线输出、波形提取。波形结果由 [runtime/waveform.rs](../../r3rust/player/src/runtime/waveform.rs) 送回界面 |
| [assets/](../../r3rust/player/assets/)、[native/](../../r3rust/player/native/)、[crates/](../../r3rust/player/crates/)、[scripts/](../../r3rust/player/scripts/) | 分别存放素材、C 内核、本地 Rust 依赖和测试脚本 |

读 Rust 目录时，`mod.rs` 通常是模块入口。例如 [library/mod.rs](../../r3rust/player/src/shell/apps/library/mod.rs) 管音乐页状态和子模块。另一种写法是让 [shell.rs](../../r3rust/player/src/shell.rs) 统筹同名的 [shell/](../../r3rust/player/src/shell/) 目录。搜 `APP_ROUTES` 和 [build_app](../../r3rust/player/src/shell/lifecycle.rs) 就能看到每个应用对应哪个实现，[app.rs](../../r3rust/player/src/shell/app.rs) 定义了它们共用的绘制、触摸和返回接口。

新增音乐类应用时，先看[音乐系统 API 接入指南](music-api.md)。[music.rs](../../r3rust/player/src/shell/music.rs) 提供共用接口，应用自己处理触摸、路由和绘制。

## 按屏幕上的功能找文件

下表从 [r3rust/player/src/](../../r3rust/player/src/) 往下找。点文件名可直接看源码。

| 想看什么 | 先读哪里 | 继续往下找 |
| --- | --- | --- |
| 桌面、图标、左右翻页 | [home.rs](../../r3rust/player/src/shell/apps/home.rs) 管格位、组件和拖排 | [pager.rs](../../r3rust/player/src/shell/apps/pager.rs) 合成翻页画面，[icons.rs](../../r3rust/player/src/shell/apps/icons.rs) 画图标和壁纸 |
| 上滑回桌面、堆叠后台、清卡 | [switcher.rs](../../r3rust/player/src/shell/switcher.rs) 的 `switch_down`、`switch_move`、`switch_up` | [motion.rs](../../r3rust/player/src/graphics/motion.rs) 算惯性和回弹，[backdrop.rs](../../r3rust/player/src/shell/backdrop.rs) 管背景模糊，[window.rs](../../r3rust/player/src/graphics/canvas/window.rs) 缩放卡片 |
| 扫卡、歌曲信息、专辑分组 | [card_scan.rs](../../r3rust/player/src/services/library/card_scan.rs) 找文件，[metadata.rs](../../r3rust/player/src/metadata.rs) 读标签，[cue.rs](../../r3rust/player/src/cue.rs) 拆分整轨 | [group.rs](../../r3rust/player/src/services/library/group.rs) 做分类、排序和匹配，[catalog.rs](../../r3rust/player/src/services/library/catalog.rs) 共享分组，[search.rs](../../r3rust/player/src/services/library/search.rs) 调度搜索 |
| 唱片架、唱片脊、随心听 | [rack.rs](../../r3rust/player/src/shell/apps/library/rack.rs) 画整架，[explore.rs](../../r3rust/player/src/shell/apps/library/explore.rs) 管滑动和预读 | [sleeve.rs](../../r3rust/player/src/shell/apps/library/sleeve.rs) 画透视和倒影，[spine.rs](../../r3rust/player/src/shell/apps/library/spine.rs) 画侧边文字，[picks.rs](../../r3rust/player/src/shell/apps/library/picks.rs) 管抽选 |
| 正在播放、歌词、队列 | [player.rs](../../r3rust/player/src/shell/apps/player.rs) 管播放页和迷你条转场 | [player/cover.rs](../../r3rust/player/src/shell/apps/player/cover.rs) 管滑动切歌，[player/words.rs](../../r3rust/player/src/shell/apps/player/words.rs) 管歌词，[player/panels.rs](../../r3rust/player/src/shell/apps/player/panels.rs) 管队列 |
| 设置、主题、首次显示文字 | [settings/catalog.rs](../../r3rust/player/src/shell/apps/settings/catalog.rs) 列出选项，[menu.rs](../../r3rust/player/src/shell/apps/settings/menu.rs) 画菜单，[preferences.rs](../../r3rust/player/src/services/preferences.rs) 保存偏好 | [theme.rs](../../r3rust/player/src/graphics/theme.rs) 定义配色，[font.rs](../../r3rust/player/src/graphics/font.rs) 管字体、字形预热和缓存，[glyph.c](../../r3rust/player/native/graphics/glyph.c) 把轮廓画成像素 |
| 控制中心、锁屏、文件管理、听书 | [sheet.rs](../../r3rust/player/src/shell/sheet.rs) 管控制中心，[lock.rs](../../r3rust/player/src/shell/lock.rs) 管锁屏 | [shelf.rs](../../r3rust/player/src/shell/apps/shelf.rs) 供文件管理和听书共用。找唱片架请看上面的 `rack.rs` |
| 均衡器、音量、蓝牙 | [settings/lab/](../../r3rust/player/src/shell/apps/settings/lab/) 管编辑界面，[eq.rs](../../r3rust/player/src/audio/dsp/eq.rs) 管调音参数 | [r3eq/](../../r3rust/player/native/r3eq/) 做滤波，[dac.rs](../../r3rust/player/src/platform/dac.rs) 控制有线硬件，[bluetooth.rs](../../r3rust/player/src/platform/bluetooth.rs) 管配对连接 |
| 充电、待机、亮灭屏 | [system/](../../r3rust/player/src/system/) 下的 `power.rs`、`charge.rs` 和 `standby.rs` | [panel_power.rs](../../r3rust/player/src/platform/panel_power.rs) 控制屏幕休眠和唤醒，[display_policy.rs](../../r3rust/player/src/runtime/display_policy.rs) 决定等待和触摸分发 |

想了解为什么可以一边滑动一边加载封面和文字，可以看 [ui_sync.rs](../../r3rust/player/src/ui_sync.rs)。界面线程尝试取后台结果，拿不到就先继续画这一帧。相关测试分散在各模块中，例如 [library/tests.rs](../../r3rust/player/src/shell/apps/library/tests.rs) 覆盖曲库交互，[offline_replay.rs](../../r3rust/player/src/offline_replay.rs) 用模拟时间回放触摸动作。

## 跟着三个操作读代码

### 点一首歌，声音从哪里来

1. [gesture.rs](../../r3rust/player/src/shell/apps/library/gesture.rs) 的 `activate` 识别歌曲行，按当前列表生成队列，把选中的歌和队列交给 `Shell::play_row`。
2. [music.rs](../../r3rust/player/src/shell/music.rs) 的 `play_indices` 接管队列，[transport.rs](../../r3rust/player/src/shell/transport.rs) 的 `play_track` 和 `start_track` 检查输出条件，满足条件时发出 `Command::Play`。音乐页另行决定是否展开播放页。[media.rs](../../r3rust/player/src/media.rs) 定义命令和共享状态。
3. [playback.rs](../../r3rust/player/src/services/playback.rs) 的 `worker` 接收命令。对本地文件，[audio.rs](../../r3rust/player/src/audio.rs) 的 `start_playback` 按格式启动解码。有线输出走 Linux 的 ALSA 接口，蓝牙输出看 [audio/output/wireless.rs](../../r3rust/player/src/audio/output/wireless.rs)。
4. `Shell::poll_playback` 读回进度和状态，供播放页、桌面组件和锁屏使用。想改进度条外观从界面读起，想查为什么断音从播放服务和音频输出读起。

### 划掉「音乐」后，为什么还在播放

两张卡都经过 [switcher.rs](../../r3rust/player/src/shell/switcher.rs) 的 `dismiss_recent`。划掉「音乐」时，`retire_app` 移出曲库界面，动画稳定后再回收它的列表、图片等资源。共享队列和播放服务继续工作。划掉「正在播放」时，还会调用 `stop_from_player_card` 保存位置、停掉解码，保留队列。可在 [resume_tests.rs](../../r3rust/player/src/shell/resume_tests.rs) 搜 `player_card_stop` 看测试如何验证。

### 同一首歌，为什么列表有图，播放页还在等

三处使用不同尺寸的封面。歌曲列表取 **64 × 64**，唱片架取 **208 × 208**，播放页取 **336 × 336**。列表命中小图时，大图可能还没准备好。

- **谁先加载**由页面决定。[音乐库](../../r3rust/player/src/shell/apps/library/mod.rs) 按可见行安排缩图，唱片架按滑动方向预读。[browser.rs](../../r3rust/player/src/services/artwork/browser.rs) 让多个浏览页面共用解码线程和缓存。[current_cover.rs](../../r3rust/player/src/services/artwork/current_cover.rs) 管当前曲与邻曲大图，[chrome.rs](../../r3rust/player/src/shell/chrome.rs) 的 `player_warm_order` 决定队列预热顺序。
- **图从哪里来**看 [cover.rs](../../r3rust/player/src/cover.rs) 和 [cover/cache.rs](../../r3rust/player/src/cover/cache.rs)。正式安装、使用默认曲库且 TF 卡满足挂载与可写条件时，可读写卡上的 `.lyra-covers-v1/`。实际显示需要的图未命中时，再从歌曲中提取、解码。扫描后的主动预热会在播放、刚操作过或可用内存不足时让行。
- **没有封面时显示什么**看 [artwork.rs](../../r3rust/player/src/shell/artwork.rs)。默认唱片图跟随主屏壁纸，原图和生成方法见[素材说明](development.md#本地歌曲默认封面)。

## 网页原型和真机如何对应

网页从 [index.html](../prototype/index.html) → [main.tsx](../prototype/src/main.tsx) → [App.tsx](../prototype/src/App.tsx) 启动。React 挂好机身和屏幕容器后，再启动 [engine/](../prototype/src/engine/)。[vite.config.ts](../prototype/vite.config.ts) 按 [engine.manifest.json](../prototype/engine.manifest.json) 的顺序组装引擎。新增引擎模块要登记在清单里。

| 功能 | 网页原型 | 真机 |
| --- | --- | --- |
| 手势与后台 | [gestures.ts](../prototype/src/engine/core/gestures.ts)、[app-switcher.ts](../prototype/src/engine/ui/app-switcher.ts) | `platform/touch.rs`、`shell/switcher.rs` |
| 唱片架 | [flow.ts](../prototype/src/engine/screens/flow.ts)、[screen.css](../prototype/src/styles/screen.css) | `library/rack.rs`、`sleeve.rs`、`spine.rs` |
| 播放页 | [now.ts](../prototype/src/engine/screens/now.ts)、[screen-chrome.ts](../prototype/src/engine/ui/screen-chrome.ts) | `shell/apps/player.rs` 和 `player/*.rs` |

原型的页面结构在 `engine/screens/`，弹层在 `engine/overlays/`，共享状态在 [state/store.ts](../prototype/src/engine/state/store.ts)，外观在 [styles/](../prototype/src/styles/)。`legacy/index.html` 是拆分前的存档。运行当前版本看[首页步骤](../../README.md#先体验原型)。

网页改动不会自动同步到设备。壁纸和图标等素材可通过 [native-art.cjs](../../r3rust/tools/native-art.cjs) 转成真机读取的 [assets/](../../r3rust/player/assets/)。要在电脑上看真机布局，用 [render.rs](../../r3rust/player/src/bin/render.rs) 离线画图，它和设备共用 Rust 界面代码。手势帧率、内存和硬件输出仍要在设备上测。

## 源码怎样变成设备上的程序

在 `r3rust/` 下，[hello/](../../r3rust/hello/) 是验证工具链的最小程序，`vendor/` 存本地依赖。播放器还带有独立的 [APE 解码器](../../r3rust/player/crates/ape-decoder/)、[MP3 解码器](../../r3rust/player/native/minimp3/) 和 [JPEG 解码器](../../r3rust/player/crates/r3jpeg/)。具体命令见[编译与预览指南](development.md)。

- **编译播放器**用 [r3rust/build.sh](../../r3rust/build.sh)。[Cargo.toml](../../r3rust/player/Cargo.toml) 定义版本和依赖，[build.rs](../../r3rust/player/build.rs) 编译 MP3、均衡器、混色和字形相关的 C 代码。输出是 `r3rust/out/rgb666/r3player666`。
- **单独更新播放器**由 [r3rust/deploy.sh](../../r3rust/deploy.sh) 转给 [display/deploy.sh](../../r3dev/display/deploy.sh)。ADB 安装完成后，旧进程仍可继续运行，下次启动才加载新版。核对运行版本见[真机指南](device.md)。
- **打整包**从 [r3dev/build.sh](../../r3dev/build.sh) 进入 [display/package.sh](../../r3dev/display/package.sh)，把原厂 1.6 升级包和编译好的播放器交给 [display/build.sh](../../r3dev/display/build.sh)。输出是 `r3dev/out/display147/single/r3proii.upt`。启动脚本和显示驱动的改动在这一步进入系统。

浏览目录时可以先跳过 `target/`、`out/`、`node_modules/`、`dist/` 和 `website/bundle/`。它们主要存依赖、构建结果和本地测量记录。需要复查测试时再看 [r3rust/tmp/qa/](../../r3rust/tmp/qa/) 下的采集脚本和 [docs/measurements/](../measurements/) 里的数据。
