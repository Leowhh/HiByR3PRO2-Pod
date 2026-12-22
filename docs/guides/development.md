# 开发、测试与交叉编译

[项目首页](../../README.md) · [文档目录](../README.md) · [真机调试](device.md)

命令从仓库根目录执行，各段独立运行。所有修改、测试和构建都使用 [r3rust/player](../../r3rust/player/)。不要单独复制 crate，`Cargo.toml` 通过相对路径引用上级 `vendor/` 下的 libc。

## 1. 宿主测试

开发环境使用 Linux。需要 Rust 和 Cargo、C 编译器、`ar`、ALSA 开发库。普通测试不需要连接设备。请先创建 `r3rust/out/` 并放入一份中文字体 `preview-font.ttf`，也可修改以下变量指向可读的 TTF 或 OTF。控制中心截图测试会直接加载字体，缺少时会在 `Text::load()` 处失败。以下配置在 Alpine 3.24、Rust 1.96.1 上验证过，Debian 系装 `libasound2-dev pkg-config` 同样可跑。首次拉取 Cargo 依赖需要网络，缓存齐全时可给 Cargo 加 `--offline`。

字体不必专门制作：Windows 上可直接复制系统黑体（`cp /c/Windows/Fonts/simhei.ttf r3rust/out/preview-font.ttf`），Debian/Ubuntu 装 `fonts-wqy-zenhei` 后指向其 TTF 即可。`r3rust/out/` 不入库，每台机器准备一次。

```sh
(
  cd r3rust/player
  export R3_FONT=../out/preview-font.ttf R3_UX_GLYPH_ASYNC=0
  cargo test --locked --lib -- --test-threads=1
)
```

macOS 或 Windows 可在 Docker 中使用 Linux 环境。下面使用 POSIX shell，Windows 请在 WSL 中执行。启动一次容器后，在容器内继续执行测试和预览，退出时用 `exit`。`--rm` 会清理容器内的 Cargo 下载缓存，挂载目录中的文件保留。

```sh
docker run --rm -it -v "$PWD/r3rust:/in" -w /in/player alpine:3.24 sh
```

```sh
# 容器内
apk add --no-cache cargo rust build-base alsa-lib-dev
export R3_FONT=../out/preview-font.ttf R3_UX_GLYPH_ASYNC=0
cargo test --locked --lib -- --test-threads=1
cargo test --locked --lib platform::touch::tests -- --test-threads=1
```

遇到 `cannot find -lasound` 时检查 Linux 的 ALSA 开发库。`--lib` 可避免把离线工具也当作播放器测试。r141 默认测试通过 324 项，另有 24 项需扩展测试环境。

## 2. 查看原生界面

[render.rs](../../r3rust/player/src/bin/render.rs) 用模拟曲库驱动同一套 Shell，在宿主生成 480 × 720 的 PPM 图片。使用上一步的字体。容器内使用容器可见的路径。

```sh
# 在 r3rust/player 下执行，容器对应 /in/player
R3_FONT=../out/preview-font.ttf R3_OUT=../out/preview \
  R3_SCENES="home library nowplaying settings" \
  cargo run --locked --bin render
```

查看 `r3rust/out/preview/home.ppm`。可用 ImageMagick 执行 `magick home.ppm home.png`。省略 `R3_SCENES` 可导出整套场景，r141 共生成 146 张。实机的字形回退、触摸和音频需单独检查。要在浏览器中操作，请使用[网页原型](../../README.md#先体验原型)。

### 复现扩展测试

r141 的 348 项测试用到中文字体、[固定曲库](../../r3rust/out/qa-ux-20261213/fixtures/library.r85-stable.txt)、[回放脚本](../../r3rust/player/scripts/stress113.sh)、封面样本及音频探针。最后两组样本只在原有开发环境中留存。以下命令假定它们已就位，在 `r3rust/player` 运行。

```sh
R3_FONT=../out/preview-font.ttf R3_UX_GLYPH_ASYNC=0 \
  R3_COVER_TEST_SAMPLES=../out/r95/samples R3_COVER_FUZZ=1 \
  R3_PREVIEW_SAMPLES=../out/r121/build/probes \
  CARGO_PROFILE_TEST_OPT_LEVEL=1 CARGO_PROFILE_TEST_DEBUG=0 \
  cargo test --locked --lib -- --include-ignored --test-threads=1
```

## 3. 生成设备程序

目标为 `mipsel-unknown-linux-musl`，需要 MIPS32r2 软浮点工具链、静态 ALSA、支持 `-Z build-std` 的 Rust 及 rust-src。仓库提供两份 Dockerfile，先构建 [r3tool](../../r3tool/Dockerfile)，再构建 [r3rust](../../r3rust/Dockerfile)。构建镜像时要访问外部镜像站。Dockerfile 使用 x86_64 的 rustup 安装程序，Apple Silicon 需启用 amd64 仿真。

```sh
docker build --platform linux/amd64 -t r3tool r3tool
docker build --platform linux/amd64 -t r3rust r3rust
sh r3rust/build.sh hello
sh r3rust/build.sh player
file r3rust/out/rgb666/r3player666
```

[build.sh](../../r3rust/build.sh) 只编译所选二进制，`hello` 可选。不传参数、传 `player` 或沿用 `rgb666` 都编译同一个 RGB666 播放器，只输出到 `r3rust/out/rgb666/r3player666`。宿主预览、单测与真机共用 XRGB8888 画布，Cargo 无需显示特性参数。通过 [ADB 更新播放器](device.md#通过-adb-更新播放器)。预期 `file` 返回 ELF 32-bit、LSB、MIPS32 rel2 和 statically linked。脚本只写本机产物。Dockerfile 的 nightly 随时间变化，`--locked` 只约束 Cargo 依赖。

### 已有的开发容器

本机复核使用已有的 `r3-perf95` 容器，`/in` 挂载仓库的 `r3rust`，工具链已装在 `/opt`，静态 ALSA 已装进交叉工具链，Cargo 缓存已备齐。先用 `docker inspect r3-perf95 --format '{{json .Mounts}}'` 确认挂载源。这个环境使用 Alpine 发行版 Rust，下面的变量只作用于本次容器进程。

```sh
docker exec -e CARGO_NET_OFFLINE=true -e RUSTC_BOOTSTRAP=1 \
  -e CARGO_TARGET_DIR=/tmp/r3-cross \
  r3-perf95 sh -ec '
  export PATH=/opt/mipsel-linux-muslsf-cross/bin:$PATH
  export CC_mipsel_unknown_linux_musl=mipsel-linux-muslsf-gcc
  export AR_mipsel_unknown_linux_musl=mipsel-linux-muslsf-ar
  export RANLIB_mipsel_unknown_linux_musl=mipsel-linux-muslsf-ranlib
  export RUSTFLAGS="-C target-feature=+crt-static -C strip=symbols -C relocation-model=static -C link-arg=-no-pie -C link-arg=-lasound -C link-arg=-lpthread -C link-arg=-lm"
  sh /in/build.sh player'
```

## 4. 按职责找代码

| 要改的行为 | 从这里读起 |
| --- | --- |
| 输入、绘制、同步翻页 | [主循环](../../r3rust/player/src/runtime/event_loop.rs)、[触摸](../../r3rust/player/src/platform/touch.rs)、[扫描周期估计](../../r3rust/player/src/runtime/phase.rs)、[唤醒策略](../../r3rust/player/src/runtime/display_policy.rs) |
| 页面路由、手势与动效 | [Shell](../../r3rust/player/src/shell.rs)、[App 契约](../../r3rust/player/src/shell/app.rs)、[滚动与缓动](../../r3rust/player/src/graphics/motion.rs) |
| 列表和文件 | [音乐库](../../r3rust/player/src/shell/apps/library/)、[文件管理](../../r3rust/player/src/shell/apps/shelf.rs)、[扫描](../../r3rust/player/src/services/library/card_scan.rs)、[标签](../../r3rust/player/src/metadata.rs) |
| 播放与输出 | [状态与命令](../../r3rust/player/src/media.rs)、[服务](../../r3rust/player/src/services/playback.rs)、[音频线程](../../r3rust/player/src/audio.rs)、[DAC](../../r3rust/player/src/platform/dac.rs)、[蓝牙](../../r3rust/player/src/platform/bluetooth.rs) |
| 设置与硬件 | [设置页面](../../r3rust/player/src/shell/apps/settings/)、[偏好](../../r3rust/player/src/services/preferences.rs)、[板级状态](../../r3rust/player/src/platform/board.rs)、[面板电源](../../r3rust/player/src/platform/panel_power.rs) |

### 本地歌曲默认封面

「设置 → 外观与显示 → 壁纸与图标 → 壁纸」提供五款壁纸。主屏壁纸决定无内嵌封面时的默认图。锁屏单独选择跟随主屏或纯色，不改变歌曲封面。「跟随唱片」优先使用曲目配色，缺图时取紫红唱机封面的天空和暗部。切换时保留真实封面，更新默认缩略图和歌曲行缓存。

| 主屏壁纸 | 偏好编号 | 图集位置（从 0 起） |
| --- | --- | --- |
| 暮光湖 | 0 | 0 |
| 纯黑 | 2 | 1 |
| 潮汐 | 3 | 2 |
| 跟随唱片 | 4 | 3 |
| 松影 | 5 | 4 |

旧版主屏和锁屏的编号 1 已停用。开机和恢复备份时主屏回到暮光湖，锁屏改为跟随主屏。锁屏纯色沿用编号 2。[菜单行](../../r3rust/player/src/shell/apps/settings/catalog.rs)和[封面图集](../../r3rust/player/src/shell/artwork.rs)按 `PAPER_IDS` 映射，避免把旧设备的编号当作新列表下标。

### 从高清源重建原生资源

普通 Cargo 构建直接读取 [assets](../../r3rust/player/assets/)。只有重新制作资源时才需要 Node、Chrome 和 `playwright-core`。在仓库根目录执行以下命令。生成器使用无头 Chrome 的离线空白页，读取本地素材。跨浏览器版本的光栅化会有差异，本轮使用 Node 20.20.2、playwright-core 1.62.1 和 Chrome 159.0.8154.110。

```sh
node r3rust/tools/native-art.cjs
node r3rust/tools/native-art.cjs --check
```

- [生成器](../../r3rust/tools/native-art.cjs)从[湖景原图](../prototype/src/assets/art-4237e3f3e3.jpg)生成 480 × 720 的 `lake.rgb`。桌面组件和快捷面板使用独立的 240 × 360 玻璃纹理。潮汐、松影和唱片渐变继续由原生画布计算。
- [图标工具](../../r3rust/tools/native-icons.cjs)读取原型 SVG 和插孔样式。12 枚应用图标各有三种材质，按目标边长的四倍采样再缩小。主图为 120 像素，后台、设置预览和听书插图分别按 34、47 和 172 像素单独生成。表盘不含指针。两枚插孔各为 80 像素。
- [五张黑胶原图](../../r3rust/tools/vinyl/)按偏好编号命名，各为 1254 × 1254。分别缩至 336 × 336 后按上表拼成 `local-art.rgb`，共 1,693,440 字节，圆角由界面绘制。
- `.rgb` 是逐行 RGB888，无头无填充。`.tile` 在全部 RGB 三元组后附加独立的 A8 平面，图集先按材质再按应用排列。播放器从原始文件直接嵌入 8 位通道。湖景和玻璃纹理在编译期展开成只读 XRGB8888 像素，图标和封面在绘制时解包。面板取每个通道的高六位。

## 5. 版本与归档

修改 [Cargo.toml](../../r3rust/player/Cargo.toml) 的 `x.y.z+数字` 版本并同步锁文件。[build.rs](../../r3rust/player/build.rs) 生成设备版本号。编译时需要 `assets/`、`crates/ape-decoder/`、`crates/r3jpeg/`、`native/minimp3/` 和 `native/r3eq/`。用 `git status --short --untracked-files=all -- r3rust/player` 核对新增文件。

保留一份可编辑源码。归档记录版本、Git 修订、工作区差异、二进制指纹、测试条件与日志。旧机上的 `out/r110` 至 `out/r140` 历史源码已压缩为各自目录下的 `player-source.tar.gz`，r141 留有 `r141.tar.gz`。这些本机归档不参与构建，旧脚本里的 `out/r版本/player` 路径已停用。

## 6. 分支与发布

每个版本走一条分支。`main` 只保留已验证的版本，改动在 `rNNN` 分支完成，合并后打同名 tag。

**单一工作区**：始终在本仓库根目录开发，[r3rust/player](../../r3rust/player/) 是唯一源码目录。不要复制 crate，也不要从 `r3rust/out/` 拉出新的开发目录。

```sh
git fetch origin
git switch main && git pull --ff-only
git switch -c r142
# 开发、测试、真机验证
git switch main && git pull --ff-only
git merge --no-ff r142
git push origin main
git push origin r142
git tag r142 && git push origin r142
```

**提交信息**：标题用 `r142: <主题>`，正文写改动点、影响的阶段耗时与证据路径。

**合并门禁**

| 检查 | 要求 |
| --- | --- |
| 版本 | `Cargo.toml` 改 `x.y.z+NNN`，设备显示 `x.y.z.NNN`，锁文件同步 |
| 新增文件 | `git status --short --untracked-files=all -- r3rust/player` 无遗漏 |
| 宿主测试 | 默认 324 项通过；扩展 348 项按 [第 1 节](#1-宿主测试)环境执行 |
| 预览 | `R3_SCENES` 导出 PPM，确认布局无回归 |
| 交叉编译 | `sh r3rust/build.sh player`，记录 `file` 输出与 SHA-256 |
| 真机 | 按[真机调试](device.md)验证，保留全部有效轮次与超限记录 |
| 文档 | 更新[开发看板](../DEV-BOARD.md)，未达门槛不标通过 |

**并行协作**

- 开分支前与推送前都执行 `git fetch`；`main` 只用 `--ff-only` 更新，不改写已推送历史，不 force push。
- 版本号先占先得：同一 `rNNN` 只由一个分支使用，另一处改动顺延到下一个版本号。
- 冲突只在分支内解决，不在 `main` 上直接改代码。

**证据归档**

- 测量数据写入 `docs/measurements/rNNN-*.csv`，随仓库跟踪。
- `r3rust/out/` 被 `.gitignore` 排除，确需入库的证据用 `git add -f` 显式添加。
- 设备程序建议作为 GitHub Release 附件，避免仓库随时间累积数 MB 二进制。
