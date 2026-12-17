# 真机调试与回退

[开发与编译](development.md) · [文档目录](../README.md) · [逐帧验收](../hardware/frames-r141.md)

适用于已安装开发启动包装、允许 ADB shell 的 R3 Pro II。原厂系统未必提供这些入口。开发机安装 Android SDK Platform-Tools，将 `adb` 加到 PATH。以下命令在宿主的 POSIX 终端执行。

## 先只读确认设备

```sh
adb devices -l
```

列表中找到状态为 `device` 的播放器。把实际序列号填到下面的变量里，后续命令用同一终端运行。

```sh
SERIAL='替换为播放器序列号'
adb -s "$SERIAL" shell 'uname -a; pidof r3player; df -k /usr/data'
adb -s "$SERIAL" shell 'for p in $(pidof r3player); do readlink /proc/$p/exe; sha256sum /proc/$p/exe; done'
adb -s "$SERIAL" shell 'cd /usr/data/r3dev && sha256sum r3player && tail -n 40 player.log'
adb -s "$SERIAL" shell 'cat /proc/mounts | grep /data/mnt; cat /sys/class/switch/*/state'
```

先核对进程数和运行路径，再比较运行中程序、磁盘文件及构建产物的哈希。磁盘文件被替换后，旧进程仍可能继续运行。开发包装还可能从 `/usr/bin/r3player` 启动。日志可能含曲名、文件路径或设备标识，分享前脱敏。

| 现象 | 优先检查 |
| --- | --- |
| 没有设备或离线 | 数据线、直连口、USB 角色与 ADB 状态。优先恢复连接，暂缓切换程序 |
| 早退、回原厂界面或重启 | `/usr/data/r3dev/player.log` 的退出码和 `adbon.log`。检查执行权限和 ELF 架构 |
| 无声或自动暂停 | 先确认插孔、蓝牙连接、输出路由和日志中的 ALSA 错误。测试用低音量 PO，检查 LO 或增益切换前先拔空耳机 |
| 曲库与文件管理不一致 | 比对实际挂载路径、音乐库扫描根目录和文件浏览范围，参照 [F01](../hardware/drivers-r140.md#tests) |

## 屏幕与性能诊断

无需设备即可用仓库的 RGB565 样本测试[转换脚本](../../r3rust/tools/fb2png.py)。

```sh
mkdir -p r3rust/out
python3 r3rust/tools/fb2png.py r3rust/tools/fb_now.raw r3rust/out/fb-check.png
```

样本是一页 480 × 720。双页转储需要先确认可见页的 `yoffset` 和步长。脚本最后四个参数是宽、高、每行像素数、起始行，步长单位为像素。

在已安排好独占屏幕的测试实例上，启动前设置 `R3_UXPROBE=1` 和 `R3_UX_DUMP=/tmp/frames.csv`。默认约 35 秒后导出，可用 `R3_UX_DUMP_AT` 指定毫秒数。给已运行的进程另开一个 shell 设置变量不会生效。等待导出后再取文件。

```sh
mkdir -p r3rust/out
adb -s "$SERIAL" pull /tmp/frames.csv r3rust/out/frames.csv
```

检查 `dropped_after_cap`、`flip_ok`、`playing`、`play_pos_frames` 和 `gesture_id`。用连续的 `flip_mono_us` 做差，`draw_us` 与 `present_us` 用于定位耗时。[验收报告](../hardware/frames-r141.md) 提供了可离线复算的数据。

## 更换程序之前

[启动包装](../../r3dev/overlay/usr/bin/hiby_player.sh) 先启动 ADB，再优先启动 `/usr/data/r3dev/r3player`。15 秒检查时若进程已经退出，包装尝试启动原厂界面。通过这一检查后程序再退出，包装会走重启流程。这个机制无法处理仍在运行的卡死进程。

1. 确认音乐已暂停、剩余空间充足、ADB 可恢复。先把当前可执行文件与需要保留的状态和偏好备份到电脑，校验备份可读且与源文件一致。
2. 先将候选传到同一文件系统的独立临时文件，核验 SHA-256、权限和版本。需要临时独占设备时，先确认当前包装和进程关系。不要直接杀掉正式进程或同时运行两个接管屏幕的实例。
3. 在维护窗口切换已验证的候选，保留旧文件和启动包装。重启后重新执行只读检查，验证 ADB、唯一进程、运行指纹、触控与播放。
4. 若启动异常，通过保留的 ADB 恢复已校验的旧程序，按需恢复对应状态，重新核对运行指纹。ADB 不可用时先恢复调试通道，避免盲目写分区。

历史 `deploy.sh`、`probe.sh` 和实验目录脚本依赖当时的进程、路径或包装，会停程序或修改启动行为。它们不适合作为通用升级命令。开发固件还可通过 [S91r3dev](../../r3dev/overlay/etc/init.d/S91r3dev) 执行卡上的 `.r3dev/init.sh`，只使用可信存储卡。
