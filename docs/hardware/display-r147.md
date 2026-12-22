# R3 Pro II · LYRA OS r147 单系统

[真机指南](../guides/device.md) · [启动入口](../../r3dev/display/player-entry.sh) · [ADB 更新](../../r3dev/display/deploy.sh) · [逐级测量](../measurements/r147-rgb666.csv)

本次从基于海贝原厂 1.6 的双模式开发机升级。该机使用 ST7701，已验证 RGB666 和 ADB。新系统开机直接以 RGB666 运行，无需试用或确认。升级包内只有 LYRA OS 播放器。原厂 Recovery 仍可独立安装 UPT。未在原厂新机上验证首次安装。

## 已安装版本

| 对象 | 字节数 | SHA-256 |
| --- | ---: | --- |
| `r3dev/out/display147/single/r3proii.upt` | 40,073,216 | `2900935fd2f966c1a7a5aeec3c0d39a167fc4fe9a4bde28cbe38ad37e24dc931` |
| 主根文件系统 | 35,897,344 | `a51b16e71abb7b5683db4e6a55723e9d081415418c24b8a0021094767063b9d2` |
| 内置播放器 | 10,247,720 | `9d9504034a81e0531c5d2292998ca2fa24c9c76479e2ec6abb27d333bd711058` |

以上指纹仅对应本次产物。重新构建后以实际清单为准。卡根的 `r3proii.upt` 已换成此包，原开发包和播放器资料已备份到电脑。勿发布私人备份。

## 启动与更新

- [构建脚本](../../r3dev/display/build.sh)校验底包和面板模块，在解包目录将 ST7701 模块的 `lcdc_data.fb_fmt` 从 1 改为 2，只保留修改后的模块。S21 挂载用户区，S22 检查连续内存并注册一次面板。HGL 预留 1 MiB。禁止运行中卸载面板。
- [主循环](../../r3rust/player/src/main.rs)核验通道、位宽、步长、容量与当前页。XRGB8888 双页为 480 × 1440，每行 1920 字节。控制器输出每色高六位。[高清壁纸、图标和默认封面](../guides/development.md#从高清源重建原生资源)保留 RGB888 颜色。
- S92 先启动 ADB，后启动播放器。已移除原厂界面、RGB565 程序、卡上启动钩子和显示选择器。旧 `display-v1.*` 标志不再生效。保留心跳守护和待机宽限，默认关闭逐帧记录。几何或更新校验失败、连续五次快速异常退出时保留 ADB，查 `/tmp/lyra-maintenance` 和 `/tmp/lyra-start.log`。
- 首次运行 `/usr/lib/lyra666/r3player.bin`。以后按[真机指南](../guides/device.md#通过-adb-更新播放器)更新。启动时核对用户区程序摘要及其对应的内置版本，换了内置版本的 UPT 不会被旧更新覆盖。校验用于识别误传和损坏，不能证明来源可信。仅连接可信主机。

## 重建升级包

修改播放器和嵌入资源时用 ADB。修改显示驱动、启动脚本或只读系统文件时重建 UPT。将海贝 1.6 原厂升级包放在 `firmware/HiBy_R3PROII_1.6/outer/r3proii.upt`，SHA-256 应为 `5efce4c9401f480c62d65e26b6f46d88d770f3d050ce0a7a439494ec99cddfc3`。打包器只读原厂包，从仓库的 [S92 包装](../../r3dev/display/player-entry.sh) 启动 ADB。准备好交叉工具链，从仓库根执行。

```sh
sh r3rust/build.sh player
docker build -t r3dev - < r3dev/Dockerfile
sh r3dev/display/package.sh
(cd r3dev/out/display147/single && shasum -a 256 -c SHA256SUMS)
```

`sh r3dev/build.sh` 与 `sh r3dev/display/package.sh` 共用这条打包路径。构建时检查播放器架构和 XRGB8888 标记，重组后用 QEMU 验证单系统启动与更新。另可在隔离的 `r3dev` 容器用 [rehearse.sh](../../r3dev/rehearse.sh) 对模拟分区演练升级，输入为匹配的原厂压缩包或已核验的 Recovery 分区副本。

## 首次单系统安装验证记录

1. 本轮 RGB666 与历史 RGB565 宿主回归各通过 447 项，各忽略 29 项。UPT 的 8 个内核块、69 个根镜像块及重组结果通过校验。[MIPS 脚本测试](../../r3dev/display/test.sh)覆盖内存不足、位深不匹配、旧标记、上传中断和内容损坏。使用本机 Recovery 副本和模拟闪存演练通过。
2. 通过原厂 TF 升级完成真机安装。主内核、两份恢复分区升级前后摘要一致，主根有效字节与新镜像相同，启动选择回到 `ota:kernel`。ADB 自动重连，运行指纹与内置程序一致。首次翻页成功，锁屏过渡完成，同一进程心跳从 11 到 13。曲库的 4,628 条记录、歌单、收藏、桌面布局和均衡器配置均保留。原柔焦编号 1 已迁移为暮光湖。
3. 旧程序先在电脑备份并逐项核对，再从设备移除。用同一版程序实测 ADB 上传、校验、安装及下次启动路径选择，运行进程未中断。核对相同后清理重复副本，当前仍用内置程序。未用另一版本重启验证。用户区可用 18,776 KiB。
4. 早期双模式版已完成 64 档灰阶数字输出测量，共 531,758 个有效采样时刻，三色各自全部命中。该记录沿用同一面板格式，本轮未重做电气测量。可用以下命令复核历史数据。

```sh
awk -F, 'NR>1 {if ($1!=n++ || $2<1000 || $2!=$3 || $2!=$4 || $2!=$5) bad=1; total+=$2} END {print n,total; exit (bad || n!=64 || total!=531758)}' docs/measurements/r147-rgb666.csv
```

TF 卡仍报告此前未正常卸载，未对已挂载卡运行修复。光学灰阶、功耗、长时间播放和手势帧率需另测。
