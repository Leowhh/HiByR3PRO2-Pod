# R3 PRO II · r95 离线交接

**结论为待真机验证。** 本机没有连接播放器，未部署、启动、停止或恢复任何设备进程。r94 的现场状态只适用于 [上一次交接](HANDOFF-20261214.md)。本次没有新的帧率、触控延迟、设备内存或真人评分结果。未改画质、分辨率、内核、驱动和验收阈值。

## 候选与证据

工作区基于 `bf1d656b9943a225f9a908bec792d85bdd2af9af`。保留 r94 和原始工作区补丁，r94 的 SHA-256 复核为 `6d4161857686914e39fff12c3416f4ae57620870632c13e7653481d022f81c20`。

| 文件 | MD5 |
| --- | --- |
| [r3player.r95](../../../r3rust/out/r95/r3player.r95) | `de5b6f302977a6e726500a371d67e5e8` |
| [qa-evinj](../../../r3rust/out/r95/qa-evinj) | `ac19d7ac434b57236b94d70f845de8a4` |
| [稳定曲库](../../../r3rust/out/qa-ux-20261213/fixtures/library.r85-stable.txt) | `fa1e60a1d5f2e282470cc85c571823c9` |
| 原始 baseline，仅作对照 | `32f9d9884494b7c1e437ae3f3267c35a` |

r95 的 SHA-256 为 `a13cdacde9665d4da0e2942e70febcb664e0fd90f24599f0b8df6f2599bc018b`。目标为静态链接的 ELF32 little-endian MIPS32r2、O32、soft-float。测试程序采用 unwind，release 仍用 abort，测试中捕获的故障不代表 release 可在 panic 后继续运行。

[离线包](../../../r3rust/out/r95-offline.zip) 含源码补丁、构建日志、工具链信息、候选、注入器、测试程序、原始测试日志、场景计划、历史诊断与 SHA256SUMS。新增 `out/r95/` 和 zip 按仓库现有规则被 Git 忽略。另一个工作区仅拉取 Git 无法取得这些本地产物。补丁以以上提交为基准，已修改的工作区无需再次应用。历史原始证据在仓库 `r3rust/out/qa-ux-2026121{3,4}/` 中。

## 落地内容

- **输入** 按文件描述符保留独立状态，以 SYN_REPORT 组装触点。重复按键、分批坐标、跨触摸未变化的轴、抬手前最后位移与 SYN_DROPPED 分开处理。统一诊断和速度采样的时钟换算。方向锁、惯性打断、返回、输入法与进度条取消都有回归用例。
- **后台工作** 状态和曲库各使用单个待写槽，写入临时文件后改名。相同状态去重，失败后允许重试，SIGTERM 走主循环退出并等待写完。文件系统容量查询和网络详情移入单任务后台采样。强杀、断电和实际存储卡延迟没有验证。
- **页面和资源** 路由切换取消旧手势，曲库变化使快照失效。歌曲、详情和网格的封面键按尺寸隔离。跨代在途合计最多 6 项，成功封面 32、失败键 64、占位缩略图 24、歌曲行 10。修正字形容量边界和页头占位重试，减少页头整屏清空和专辑字符串复制。
- **专辑实验** `R3_UX_ALBUM_SPANS=1` 才开启 1∶1 RGB565 圆角复制。裁剪、边角和非紧凑 stride 的逐像素比较通过。默认关闭，先在同一二进制上只改变该变量，再决定是否保留。
- **观测** `R3_UXPROBE=1` 使用定长 80 列记录，保留原 48 列前缀。新增 pan 起止、成功标记、触点终点、移动次数、读取上限、队列可读性、页面、查询代际、滚动范围、封面和字形队列、实际播放位置等。专辑拆分为请求、查找、贴图、测量、文字绘制。后置预取计入下一帧的 `prev_prefetch_us`。未绘制该页面的帧不会沿用旧的曲库分段数据。
- **回退** `R3_UX_LEGACY=1` 关闭新坐标和速度窗口，并回退同步字形。仍共享修正后的 SYN 解析器，不能冒充原始 baseline。可分别用 `R3_UX_INPUT=0`、`R3_UX_GESTURE=0`、`R3_UX_INDEX=0`、`R3_UX_ROWCACHE=0`、`R3_UX_SAVE=0` 做单项对照。默认保留旧帧门槛，`R3_UX_FRAME=1` 属于明确记录的实验条件。

## 离线验证

| 检查 | 结果和范围 | 包内日志 |
| --- | --- | --- |
| Linux ARM64 主机测试 | 69 项通过，含忽略项、状态落盘、内存清理、搜索代际、手势、CUE、播放队列和场景回放 | host.log |
| MIPS 用户态 QEMU | 68 项通过。调用宿主 shell 的轨迹回放仅在主机编译 | qemu.log、qemu-samples.log |
| 六条场景 | 一组共 392 个动作。压力 20 轮共 281 个动作，转场 5 轮共 41 个动作，另有歌曲、专辑、搜索、100 次移动。默认、实验贴图、legacy 和同步搜索关闭行缓存分别执行 | plans/、host.log、replay-*.log |
| 搜索 | 5015 首、224 张专辑，`dzq` 为 12 条。312 组等价用例共 130390 次字段比较，另拒收 190 次过期结果 | equiv.log、host.log |
| JPEG | vendor 5 项通过。仓库样本、合成渐进图与截断图覆盖 20 组完整解码比较、3 组 DC 目标、192 次确定性变异。没有从设备读取封面 | jpeg.log、host.log、qemu-samples.log |
| 脚本 | Python 10 项通过。21 个 shell 脚本通过语法检查。模拟 ADB 的成功和错误 MD5 两条路径均符合预期，错误轮保留证据 | analyzer.log、mock.log |
| 注入器 | MIPS 模拟器写普通文件，按 16 字节解析 310 条事件，逐条核对按下、100 次移动与唯一抬手，终点 (240,250) | injector.log、input100.bin |

回放使用真实 Shell、绘制代码、脚本坐标和稳定曲库，时钟由测试推进。字体使用本机 Arial，缺少设备的中文及备用字库、音频文件和真实显示管线。回放不会测量触摸上报率、帧预算、真实播放或设备 RSS。搜索线程的故障注入测试故意触发一次 panic，日志保留该事件。编译日志仍有未使用代码与依赖警告。

## 历史证据与未通过项

[统计工具](../../../r3rust/tmp/qa/interaction_report.py) 遍历了 44 个历史运行目录，其中 12 个有 UX CSV。历史轮都只作诊断。其余轮缺少 UX CSV 不表示原有 prof 绘制数据失效。没有将这些数据计作 r95 成绩。

| 证据 | 观测 | 下一次应检查 |
| --- | --- | --- |
| r93 专辑 seq 144 | 绘制 85938 µs，线程 CPU 42494 µs，列表 69085 µs，封面 36681 µs，文字 30454 µs | 同轨迹按五段定位。墙钟与 CPU 差 43444 µs，尚不能据此认定为 I/O 或调度 |
| r93 搜索 seq 148 | 邻帧间隔 81209 µs，输入到提交 51100 µs，页头 23185 µs，绘制 37846 µs，线程 CPU 12969 µs | 区分按键、查询发布、首次结果和滚动，核对页头重建及字形补齐 |
| r89 搜索内部脚本 | 绘制 P95 从 15.6 ms 到 21 ms，回退约 34.6%，超出 10% 上限 | 同曲库复测，不用 r88 其他页面收益抵消 |
| r94-stress20-final | 末 10 轮 RSS 极差 188 KB，线程极差 0。旧轨迹不能证明覆盖完整页面 | 新脚本的曲库返回落点改为 y=100，逐轮核对页面、查询和有效移动 |

AC-1 缺设备注入及关键帧，AC-2 缺四场景提交间隔和延迟，AC-3 缺最终交替轮与真机资源趋势，AC-4 缺真人评分，AC-5 缺独立终审、设备恢复和验证。均保留未验收状态。本次没有提交、推送或维护 AOCI，索引仍过期。恢复上下文时索引交付显示不全，未取得新的完整认知认证。

## 离线复跑

仓库根目录可执行以下命令。历史报告会保留全部运行目录及每轮不合格原因。

```sh
(cd r3rust/tmp/qa && python3 -B -m unittest -v)
R3_SCENE=stress sh r3rust/tmp/qa/stress20.sh --plan
python3 -B r3rust/tmp/qa/interaction_report.py r3rust/out/qa-ux-20261214/runs/* --out /tmp/r3-history.json
```

本机没有原来的 `r3rust:latest` 构建环境。本次将仓库的 `r3rust` 挂载为 `/in`，在 ARM64 Alpine 3.24.2 内使用 Rust 1.96.1、rust-src、GCC 11.2.1 muslsf、静态 ALSA 1.2.14 和 QEMU 11.0.5。交叉工具链放在 `/opt/mipsel-linux-muslsf-cross`。参考仓库的 Dockerfile，将目标 libgcc_eh.a 作为 libunwind.a，ALSA 安装到该工具链的 mipsel-linux-muslsf 前缀。包内 `cargo-mips.sh` 用 RUSTFLAGS 避免引入宿主 /usr/lib，未改项目 Cargo 配置。工具链和依赖缓存不随包分发。

准备 Linux 主机的 ALSA 开发库、可读取的字体文件、上述交叉工具链和 Cargo 依赖后，在 `/in/player` 执行。字体路径按实际环境指定。测试用 JPEG 目录在离线包里。

```sh
export R3_FONT=/tmp/test.ttf R3_UX_GLYPH_ASYNC=0
export R3_COVER_TEST_SAMPLES=/in/out/r95/samples R3_COVER_FUZZ=1
CARGO_PROFILE_TEST_OPT_LEVEL=2 cargo test --locked --bin r3player -- --include-ignored --test-threads=1 --nocapture
rustc --edition=2021 -O ../tmp/qa/search_full_equiv.rs -o /tmp/r3-equiv
/tmp/r3-equiv ../out/qa-ux-20261213/fixtures/library.r85-stable.txt
sh ../out/r95/cargo-mips.sh test --locked --bin r3player -Z build-std=std,panic_unwind --target mipsel-unknown-linux-musl --no-run
sh ../out/r95/cargo-mips.sh build --locked --bin r3player -Z build-std=std,panic_abort --target mipsel-unknown-linux-musl --release
qemu-mipsel ../out/r95/r3player-tests --include-ignored --test-threads=1 --nocapture
/opt/mipsel-linux-muslsf-cross/bin/mipsel-linux-muslsf-gcc -std=c11 -O2 -Wall -Werror -march=mips32r2 -no-pie -static -s -o /tmp/qa-evinj ../tmp/qa/evinj.c
```

上面的 QEMU 命令验证包内冻结的测试程序。复测新构建时，改用 cargo test --no-run 打印的 Executable 路径。容器主机测试使用本地已缓存的锁定依赖，MIPS 构建使用 Cargo 自身的依赖缓存。

## 接回设备后

1. 先按 [r94 交接第 2 节](HANDOFF-20261214.md#2-当前设备状态非常重要) 重新核对当前进程、二进制、磁盘余量和五份原始备份。使用者确认允许测试的候选及最终正式版本后再启动。脚本不负责部署候选，禁止把未知文件当作正式播放器。保留原件，核对候选和注入器的 MD5。
2. 执行一次 `input100`，再单独执行 `transition` 加 `R3_QA_SEEK=1`。核对唯一次请求、独立 ACK、超时、两次真实前进及音频启动。脚本对已知 MP3 暂以 1152 个采样帧作位置误差检查，超时 1500 ms。其他编码和 CUE 要按实际曲目复核。功能日志与性能轮分开。
3. 对专辑先用同一 r95 对照实验开关关闭及开启，比较全部长帧、P95、显示正确性和采样开销。无收益就维持默认关闭。搜索核对键盘切英文、输入 dzq、发布 12 首和交替方向的有效位移。沿用历史同向滑动会在列表末端停住。
4. 对 `songs`、`albums`、`search`、`transition` 分别执行原始 baseline、候选和 legacy 的交替对照，每组至少 3 个有效轮。保留失败、首轮和不完整轮，按场景归档，禁止从最好轮推导结论。baseline 使用 `-Version baseline` 且不设 UXPROBE。原程序没有逐帧 UX CSV，不能推算其输入延迟。已有 prof 内部脚本只用于各版共同支持的绘制与内存指标。
5. 单独运行 `stress` 并设置 `R3_UX_STRESS=1`，预触碰 8192 条记录，常规探针为 4096 条。检查 dropped_after_cap、20 条独立采样、每轮路由、末十轮 RSS 极差 ≤512 KB、线程差 ≤1 及 RSS、VmData 和排队趋势。真实曲目覆盖播放、切歌、CUE、封面、听感与输入法取消。
6. 至少三段独立轨迹分别留存慢拖、快甩、点击取消和边缘返回的原始操作、时间、设备、版本、曲目、关键帧、评分人及五项评分。按 spec 每项 ≥3，总分 ≥18/20。代码冻结后由独立新上下文复核。核实正式版本后才按原交接第 8 节恢复并核对唯一进程、配置、首页和 MD5。

下例仅供完成设备准备后执行。默认配置恢复使用 qa-original，随后切到稳定曲库。每次使用新 RunId，脚本拒绝覆盖既有目录、拒绝停止身份不符的进程。若遇未取回的旧 CSV 或日志，先归档再复跑。主机通过 ADB 环境变量或 PATH 寻找 adb。

```powershell
$qa = 'r3rust/tmp/qa'
$fixture = 'r3rust/out/qa-ux-20261213/fixtures/library.r85-stable.txt'
& "$qa/invoke.ps1" -RunId r95-albums-c1 -Version candidate -ExpectedMd5 de5b6f302977a6e726500a371d67e5e8 -Prof -Settle 45 -Timeout 720 -LibrarySrc $fixture -TouchFile "$qa/stress20.sh" -ExtraEnv 'export R3_SCENE=albums R3_UXPROBE=1 R3_UX_FRAME=1'
$runs = Get-ChildItem r3rust/out/qa-r95/runs -Directory
python -B "$qa/interaction_report.py" $runs.FullName --out r3rust/out/qa-r95/report.json
```

统计窗口从每次按下后首个提交开始，包含抬手、惯性、转场和首次目标页面发布。排除手势之间的空闲时间，不按耗时删长帧。滚动以边界内的位移累计，静止和纯橡皮筋不充当有效滚动。每轮至少 300 个真实交互呈现帧，样本不足需延长轨迹。报告给出分阶段分布、Top 20 原始帧、时钟有效性和队列情况。

原阈值为大于 16129、33000、50000 µs 的次数均为零。历史实测约 16234 µs 的面板节奏单列作参考，仍可能超过理论阈值。延迟从最早有效 evdev 时间算到 FBIOPAN_DISPLAY 返回，P95 ≤32000 µs，最大 ≤50000 µs。该代理指标不能证明物理扫描完成。单轮阈值判断不能替代完整 AC。若仍失败，保留原证据，在继续架构优化、接受响应预算或另行授权画质和显示调整之间由用户选择。
