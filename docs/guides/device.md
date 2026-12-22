# 真机调试与 ADB 更新

[开发与编译](development.md) · [文档目录](../README.md) · [逐帧验收](../hardware/frames-r141.md) · [RGB666 单系统](../hardware/display-r147.md)

适用于已安装开发启动包装、允许 ADB shell 的 R3 Pro II。原厂系统未必提供这些入口。开发机安装 Android SDK Platform-Tools，将 `adb` 加到 PATH。以下命令在宿主的 POSIX 终端执行。

## 先只读确认设备

```sh
adb devices -l
```

列表中找到状态为 `device` 的播放器。把实际序列号填到下面的变量里，后续命令用同一终端运行。

```sh
SERIAL='替换为播放器序列号'
adb -s "$SERIAL" shell 'uname -a; pidof r3player.bin; df -k /usr/data'
adb -s "$SERIAL" shell 'for p in $(pidof r3player.bin); do readlink /proc/$p/exe; sha256sum /proc/$p/exe; done'
adb -s "$SERIAL" shell '/usr/bin/lyra-display status; tail -n 40 /usr/data/r3dev/supervisor.log'
adb -s "$SERIAL" shell 'cat /proc/mounts | grep /data/mnt; cat /sys/class/switch/*/state'
```

先核对进程数和运行路径，再比较运行中程序、磁盘文件及构建产物的哈希。磁盘文件被替换后，旧进程仍可能继续运行。`selected` 表示下次启动选择，当前进程以 `/proc/<pid>/exe` 为准。日志可能含曲名、文件路径或设备标识，分享前脱敏。

| 现象 | 优先检查 |
| --- | --- |
| 没有设备或离线 | 数据线、直连口、USB 角色与 ADB 状态。优先恢复连接，暂缓切换程序 |
| 播放器未启动或多次早退 | 查 `/tmp/lyra-maintenance`、`/tmp/lyra-start.log`、`/tmp/r142-run.log` 和 `/tmp/adbon.log`。检查执行权限和 ELF 架构 |
| 无声或自动暂停 | 先确认插孔、蓝牙连接、输出路由和日志中的 ALSA 错误。测试用低音量 PO，检查 LO 或增益切换前先拔空耳机 |
| 曲库与文件管理不一致 | 比对实际挂载路径、音乐库扫描根目录和文件浏览范围，参照 [F01](../hardware/drivers-r140.md#tests) |

## 屏幕与性能诊断

无需设备即可用仓库的 XRGB8888 模拟画面样本测试[转换脚本](../../r3rust/tools/fb2png.py)。

```sh
mkdir -p r3rust/out
python3 r3rust/tools/fb2png.py r3rust/tools/fb_now.raw r3rust/out/fb-check.png
```

RGB666 面板使用小端 XRGB8888。样本由宿主回放生成，单页 480 × 720，每行 1,920 字节，共 1,382,400 字节。脚本的可选参数依次为宽、高、每行像素数和起始行，旧调用末尾的 `32` 仍可保留。单页使用默认值。完整双页转储先核对 `yoffset`，前台在第二页时追加 `480 720 480 720`。

抓取真机画面时，将 [fb_read.c](../../r3rust/tmp/qa/fb_read.c) 和同目录的 `fb_layout.h` 一起交叉编译，把生成的 `fb-read` 放在设备的 `/usr/data/r3dev/fb-read`，或用 `R3_QA_FB_READ` 指定其路径。在设备端运行 [probe.sh](../../r3rust/probe.sh) 会读取当前可见页到 `/tmp/panel.raw`。读取期间发生翻页会重试。只在成功时拉取，不改启动脚本或重启进程。

在已安排好独占屏幕的测试实例上，启动前设置 `R3_UXPROBE=1` 和 `R3_UX_DUMP=/tmp/frames.csv`。默认约 35 秒后导出，可用 `R3_UX_DUMP_AT` 指定毫秒数。给已运行的进程另开一个 shell 设置变量不会生效。等待导出后再取文件。

```sh
mkdir -p r3rust/out
adb -s "$SERIAL" pull /tmp/frames.csv r3rust/out/frames.csv
```

检查 `dropped_after_cap`、`flip_ok`、`playing`、`play_pos_frames` 和 `gesture_id`。用连续的 `flip_mono_us` 做差，`draw_us` 与 `present_us` 用于定位耗时。[验收报告](../hardware/frames-r141.md) 提供了可离线复算的数据。

## 验证三个启动阶段

1. 冷启动时，原厂 `S11jpeg_display_shell` 在后台等待 `/dev/fb0` 出现后选图。r147 单系统在挂载用户数据后的 S22 注册面板。`theme:1` 对应浅色 `/etc/logo1.jpeg`，`theme:2` 对应黑底 `/etc/logo2.jpeg`。未知标记走原厂默认图。只重启应用看不到这一段。
2. [播放器启动页](../../r3rust/player/src/runtime/startup.rs) 使用网页原型 `#startup` 的字标和型号。两个遮罩为 8 位覆盖率，分别从 480×720 画面截取 300×60（90,287）和 108×24（186,390）。自动模式按播放器当地时间判断，07:00 至 19:00 前用浅色。
   LYRA OS 从首帧起固定显示，150 毫秒后 R3 Pro II 在 450 毫秒内渐显。字库加载与渐显并行。
3. [主循环](../../r3rust/player/src/runtime/event_loop.rs) 预绘完成后，用 320 毫秒从完整字标过渡到当前锁屏或桌面。锁屏开启时应直接看到锁屏，不能短暂露出桌面。收到输入立即结束过渡。脚本、压力场景和预览不执行这段过渡。

检查 `lyra model` 和 `lyra desktop` 日志。后者记录绘制次数，`lock=1024` 表示锁屏，`lock=0` 表示桌面。只出现一帧时要核对首帧后的预绘是否占用了动画时间。验证中间画面时，应按当时的 `yoffset` 从映射的双页缓冲取图。本机直接读 `/dev/fb0` 只能取得第一页，可能读到上一帧。

[首屏同步](../../r3rust/player/src/platform/boot_logo.rs) 在正式程序启动时只读核对。运行中换色稳定 3 秒后才同步，预览、脚本和压力测试跳过。自动模式关机跨过日夜分界时，HiBy 仍显示上次同步的颜色，LYRA OS 按开机时间显示。可以分别选择深浅色，等日志确认后再冷启动验收。

```sh
adb -s "$SERIAL" shell 'grep -E "first frame at|boot-logo|first flip|lyra model|lyra desktop" /tmp/r142-run.log | tail -10'
adb -s "$SERIAL" shell 'nanddump -q -s 0x20000 -l 7 /dev/mtd5 -a'
```

主题标记在原厂 OTA 分区的第二个 128 KiB 擦除块，首块保存升级选择信息。换色前先备份分区并校验。擦写过程中不要断电。若块布局、坏块检查或写后回读异常，先保留日志，切勿直接整分区擦除或跨块补写。

## 待机唤醒后重启的取证

先保全日志，再重启或更换程序。单系统的 `/usr/lib/lyra666/supervisor` 复用[守护脚本](../../r3dev/player-supervisor.sh)，实际进程为 `r3player.bin`。以下命令在本地新建目录，日志含个人信息，请勿直接提交。

```sh
dest=$(mktemp -d)
adb -s "$SERIAL" shell 'date; cat /proc/uptime; cat /usr/data/r3dev/heartbeat' > "$dest/status.txt"
adb -s "$SERIAL" shell dmesg > "$dest/dmesg.txt"
for log in /tmp/lyra-start.log /tmp/adbon.log /tmp/r142-run.log /usr/data/lyra/logs/events.log /usr/data/r3dev/supervisor.log /usr/data/lyra/logs/ui-diag.log /usr/data/lyra/logs/ui-diag.log.prev /usr/data/lyra/logs/ui-diag.log.part; do
    if adb -s "$SERIAL" shell "test -f '$log' && echo present" | grep -q present; then
        adb -s "$SERIAL" pull "$log" "$dest/"
    fi
done
```

- 对齐守护日志、系统启动记录的 UTC 和事件、界面日志的 Unix 毫秒。守护日志出现 `hang` 和 `restart after hang` 才能确认它执行了超时恢复。`beat_stale` 仅说明启动时读到旧心跳，切换应用也可能产生。
- 亮度修订版启动时将超过 128 KiB 的界面日志改名为 `.prev`，运行中累计到 256 KiB 后在下一批写入前轮转为 `.part`，每类仅保留一份。结合时间戳查找 `resume`、触摸、面板和路由状态。内核环形缓冲和 `/tmp` 只覆盖本次系统启动。
- 2026-12-19 北京时间的现场中，02:34:37 进入待机，02:35:32 从 mem 返回，02:35:35 守护恢复，02:36:01 系统启动脚本重新运行。上次心跳为 `NowPlaying`，没有播放标记。没有守护超时、子进程退出或上次内核崩溃记录，复位触发原因未定。

## 用户数据与恢复

从播放器 `e03d6b5c` 起，正常启动在读取偏好之前调用 [storage.rs](../../r3rust/player/src/services/storage.rs)。内置 NAND 的 `userdata` 挂载在 `/usr/data`，`/data` 指向同一处。以下路径均相对于 `/usr/data/lyra/`。

| 路径 | 内容 |
| --- | --- |
| `schema-version` | 目录格式版本，当前为 2 |
| `config/` | 偏好、深浅模式、均衡、蓝牙最近设备和可选的卡保护记录 |
| `apps/home/` | 桌面布局，包括兼容旧布局的文件 |
| `shared/music/` | 与队列配套的曲库顺序、个人资料库、歌单、评分、播放记录、收藏和歌词偏移 |
| `state/state.txt` | 当前曲目、进度、队列、播放模式、音量和搜索记录 |
| `backups/manual/` | 用户在界面上主动创建的备份 |
| `backups/auto/` | 每个受保护文件的一份独立可恢复版本 |
| `cache/`、`logs/` | 可重建的标签缓存、播放器事件和触摸日志。TF 卡封面缓存仍在卡上 |

**升级前先暂停并备份到电脑。** 旧版从 `/usr/data/r3dev/` 备份上表对应的原文件，至少一起保存 `state.txt` 和 `library.txt`，队列的 `qidx` 依赖曲库顺序。新版直接保存整个 `lyra` 目录。用私有目录保管文件，并比对设备和主机的 SHA-256。不要在播放器写入时替换文件。

只有目标目录不存在时，才会从 `r3dev` 按清单复制到同盘暂存目录 `.lyra-v2.import`，回读校验并一次改名发布。中断后重新启动会按源文件重新构建暂存内容。成功后旧副本保留，后续修改只进入新目录。旧版固件内置播放器仍读取旧副本，切回后新增的改动不会跨版本自动合并。守护程序的心跳、休眠标记及守护日志仍使用 `r3dev`。调试旧脚本前核对其中的数据路径。

**恢复时保留校验头。** 受保护文件第一行为 `lyra2` 和 CRC32，覆盖文件名、一个零字节及原始正文。正文版本和原文件名保持兼容。首次写入即建立副本，内容变化时保留上一次有效版本。启动时单份丢失或损坏会从另一份补齐。曲库索引和标签缓存沿用原格式。创建快照、排查断电时请同时保存主文件和副本，滚动备份不保证多个文件处于同一时刻。

遇到未知目录版本或主副本均损坏，播放器会报错退出，现有固件保留 ADB。先读 `/tmp/r142-run.log` 并备份现场，在停止播放器写入的情况下，用同一代已校验的完整备份恢复。避免删除版本文件、只改单份正文或清空用户区。两份文件都不存在时按未创建处理。

**刷回原厂。** [1.6 升级清单](../../firmware/HiBy_R3PROII_1.6/upt/ota_v0/ota_update.in)列出内核和根文件系统。原厂设置 `/data/user.json`、`user.json.bak`、`eq.ini`、`theme_id` 不在 LYRA 导入范围。常规升级预计保留它们。无线服务仍可使用系统级的 Wi-Fi 和蓝牙资料。清除用户区、量产全擦或恢复出厂前请另做离机备份。

### SQLite 音乐库

目录版本保持为 2。[SQLite 服务](../../r3rust/player/src/services/library/database.rs)将个人资料留在机身，可重建的曲库保存在相应的 SD 卡上。

| 位置 | 内容 | 标识及版本 |
| --- | --- | --- |
| SD 卡根目录 `.lyra-library-v1/` 下的 `catalog.sqlite3` 和 `catalog-b.sqlite3` | `songs` 存曲目、分轨、五种分类和带校验的源标签，`metadata` 存卡片标识摘要、代次、曲库标识、搜索候选信息、标题顺序及校验值 | `LYRC` 2，兼容读取 1 |
| 机身 `/usr/data/lyra/shared/music/music.sqlite3` | `collection` 存收藏、歌单、最近添加、评分和播放记录 | `LYRA` 2，迁移完成前兼容 1 |

**升级与恢复。** 原有合库版本 1 仍能保存个人资料。旧快照缺少卡片标识时，首次启动会核对卡上曲目。匹配时只提取校验通过的分类和搜索信息，把它们和扫描的曲目写入新卡库。其他情形在后台从音频重建。卡上索引写入成功或命中后，后台会核对机身库和受保护文件，在空间允许时用独立暂存文件重建个人资料库，回读、校验再替换。中断时保留可用的机身资料。未知版本和其他应用的库不会被覆盖。

- 机身 `library.txt` 保留队列下标所需的曲序和启动字段，和 `state.txt` 配套备份。九列标签缓存、偏好、进度和歌词偏移沿用原文件。收藏、歌单仍先提交带校验头的文件，再同步个人资料库，失败下次启动重试。旧版可读这些文件。
- 开机或自动扫描模式下同卡重插时，卡片标识匹配才提前预取索引。同卡重插触发扫描后先按原曲序恢复暂停队列，后台再按路径和分轨起点核对。扫描以实际目录为准，容量相同仍检查改名、删除和标签变化。关闭音乐窗口不丢弃共享索引。
- 在“更新音乐库”中选择“立即扫描”，按路径、大小和修改时间复用源标签，重新解释 CUE。首次从卡库版本 1 升级需要读取一次全部音频标签。若等长改写文件且修改时间未变，或落在 FAT 同一时间刻度内，可用“完整扫描”强制重读。手动扫描模式保持有效。
- 两份正式卡库按有效代次轮换。当前使用的文件只读，更新在同目录的 `catalog.new` 内进行，必要时使用 `catalog-retry.new`。首次建立第二份时可从当前版本 2 复制，之后将旧一代移入暂存，按路径、分轨起点及同起点序号只更新差异行，再更新分类和搜索校验。同步文件、检查 SQLite、核对挂载和任务代次后才改名并同步目录。拔卡会作废旧任务。不要将遗留的暂存文件手动改成正式库。
- 卡上预留 256 MiB 及 1 MiB 余量。只读或受保护的卡可读匹配的索引，无法保存时用内存结果。读取不完整时放弃发布。日志 `grep 'sqlite:' /tmp/r142-run.log` 中 `catalog hit (SD)` 表示卡库命中，`catalog stored (SD)` 表示写入成功。`standby upserts` 和 `deletes` 记录相对旧一代的写入行数，可能包含上一轮变动。
- 只有机身资料库沿用 ADB 预留规则。取播放器体积与 11 MiB 的较大值，加安装器所需的 1 MiB 和额外的 512 KiB，每次打开最多允许增长 3 MiB。事务日志、其他文件和后续程序体积仍影响实际余量。更新前核对 `df -k /usr/data` 和目标程序字节数。

备份前暂停播放器并等待扫描、索引写入结束。保存整个机身 `lyra` 目录及可能存在的 SQLite 事务日志，核对前后两次清单和摘要。卡上两份正式库可以随卡一起另存，也可由音源重建。恢复以带校验头的个人文件、曲库顺序和队列为准。若需转存损坏的数据库及日志，先停止写入。不要用旧库单独覆盖新的收藏、歌单或把原来的机身合库直接复制到卡上。

日常取卡建议正常关机后再拔卡。同步写入后热拔仍可能触发 FAT 未正常卸载警告。两个卡库共享同一文件系统，无法覆盖介质损坏或文件系统损坏。遇到警告先另存重要文件，在卸载状态下检查文件系统，勿对挂载中的卡执行修复。

## 通过 ADB 更新播放器

适用于 `lyra-display status` 返回 `platform=lyra-r3proii-rgb666-v1` 的开发机。先确认机型、序列号、供电、剩余空间和可恢复的备份。主机从仓库根目录执行以下命令，`SERIAL` 沿用前面的值。

```sh
sh r3rust/build.sh player
sh r3dev/display/deploy.sh "$SERIAL"
adb -s "$SERIAL" shell '/usr/bin/lyra-display status'
```

[部署脚本](../../r3dev/display/deploy.sh)只上传 `r3rust/out/rgb666/r3player666`。[设备端](../../r3dev/display/lyra-display)核对可用空间、MIPS ELF、RGB666 构建标识和 SHA-256，先同步校验标记，再在同一文件系统内改名为 `/usr/data/lyra666/r3player.bin`。上传失败时排除原因后重跑。空间不足时先备份并核对旧开发文件，保留新旧用户目录和原厂资料。

看到“播放器更新已校验并安装”且 `selected=/usr/data/lyra666/r3player.bin` 后，暂停播放并正常重启。重连后重新核对进程路径、运行摘要、首帧和心跳。部署时不强制退出旧进程。若新程序启动失败，可通过保留的 ADB 重新安装匹配的 RGB666 程序。检查启动链和显示模块时参照[单系统记录](../hardware/display-r147.md)。

`sh r3rust/deploy.sh "$SERIAL"` 调用同一个部署脚本。不要在运行时卸载面板或同时启动第二个播放器。
