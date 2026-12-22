# 开发看板

[文档目录](README.md) · [历史迭代与缺陷](archive/sprints.md) · [需求编号](archive/requirements.md)

## 当前开发 · r148

[r148 开发计划](r148.md) 以 `main` 的 `7fa3dc0` 为起点。本轮覆盖 Wi-Fi 连接与 OTA、指示灯异常闪烁、USB 工作模式与独立 ADB 开关、全面屏手势、桌面壁纸重绘、音频链路与驱动补全。分支已建立，功能与真机验收待开展。设备基线仍为 r147。

## 待排期 · r150

[r150 开发计划](r150.md) 统一跟踪后续优化和 r147 未完成的 [7 组手势专项](r150.md#全面屏手势与堆叠后台专项验收)及 [2 项交付要求](r150.md#r147-结转交付)。优先核对取卡、资料恢复与深睡续播，再处理增量扫描、应用开合和唱片架快滑。独立应用与固件发布另列。

## 真机基线与实测记录 · r147

当前真机通过 ADB 运行 `d528bc88`。同卡 4,628 首，新增、修改或删除一首到索引就绪的三轮中位耗时降至约 7 秒。实际拔插一次，约 0.39 秒恢复暂停队列，0.92 秒命中索引，12.10 秒完成后台扫描。删除时单看扫描阶段比旧版慢 1.36 秒。见[增量更新与同卡恢复](r147.md#增量更新与同卡恢复)和[备份与恢复](guides/device.md#sqlite-音乐库)。

`00e9fbd1` 将曲库、分类和搜索索引移至各自 SD 卡，机身个人数据库由 1,148 KiB 缩至 156 KiB。再次重启命中卡库，预取 4,628 首耗时 810 毫秒。两次回读核对全部曲目及 677 条个人记录。见[SD 卡迁移验证](r147.md#sd-卡曲库数据库)。

`63e382cb` 在 `e03d6b5c` 的用户目录上增加 SQLite 音乐库。4,628 首同卡三轮，“音乐流派”显示前两行的中位耗时从 22.74 秒降至 34.09 毫秒，列表操作 RSS 增加 1,048 KiB。参阅[同机对照](r147.md#sqlite-曲库与分类)。

### P6 共享服务

P6 基于 `dcbe0acc` 抽离共享音乐服务，真机播放器 `354bfdff` 通过 ADB 安装。曲库、封面和播放控制可以由其他内置应用直接调用。当前唱片架仍在音乐应用内。见[音乐 API 接入指南](guides/music-api.md)和[P6 验证记录](r147.md#p6-共享音乐服务)。

### 前一阶段工程重构

上轮以修复深睡恢复的 `6646bb77` 为基线，播放器重构版 `dcbe0acc` 已通过 ADB 在开发机启动。宿主含设备字体在内的 623 项测试通过。详见[工程分层](guides/code-map.md#真机播放器的分层)和[验证范围](r147.md#播放器工程重构)。

### 上轮播放页缓存

`5aac0856` 为缓存专项版本。宿主 617 项测试通过。播放页新增 TF 卡 336×336 原尺寸预热缓存，保留原来的按需缓存。[16 组新增缓存配对](measurements/r147-covers.csv)像素和色板全部一致，缓存读取与原曲解码的中位耗时分别为 20.245 和 173.605 毫秒。测量仅覆盖已命中的样本。重启后已核对播放断点和队列。

### 上轮首屏文字与封面

开发机已通过 ADB 更新到 `bb6c19f3`，宿主 614 项、设备专项 5 项测试通过。播放页切歌直接复用已预读的 336 像素封面，测试队列 4 次往返切换均在松手当帧接上目标图。音乐与设置共用 44 号首页标题，首次绘制时补齐可见字形。同卡暂停回放 36 个动作，触及占位字形的帧从 `eff9a408` 的 23/982 降至 0/963。列表滑动仍有 10/451 帧等待可见封面，上版为 8/451 帧。唱片架快滑维持 30.80 fps。实播切歌、全冷缓存和功耗仍待验证。详见[本轮口径和限制](r147.md)及[逐帧记录](measurements/r147-loading.csv)。

### 之前的交互基线

[r147 原生交互与真机报告](r147.md) 记录了通过 ADB 更新并核验的 RGB666 播放器 `8d674ca9`。宿主 587 项测试通过。同卡暂停回放 85 个动作，平均 59.52 → 60.61 fps，超限从 106/3,038 降至 51/3,079，其中打开应用和点后台空白退出合计 64 → 40。RSS 中位数增加 20 KiB，峰值减少 1,248 KiB。扫描后在 TF 卡空闲预热列表图和专辑图。独立唱片架快滑 30.70 → 32.65 fps，仍需优化透视绘制、音乐冷启动和后台退出，并补测播放与功耗。见[逐帧记录](measurements/r147-launch.csv)、[内存采样](measurements/r147-launch-rss.csv)、[唱片架](measurements/r147-sleeves.csv)、[缓存配对](measurements/r147-covers.csv)和 [r146 音频对照](hardware/audio-r146.md)。

## 历史基线 · r145

设备版本 **1.0.0.145**。唯一开发目录为 [r3rust/player](../r3rust/player/)。逐帧口径自 r142 起为 60 fps（相邻同步翻页间隔 ≤ 16.667 ms，且不允许 2× 面板周期漏帧），证据见[逐帧报告](hardware/frames-r144.md)。

| 工作项 | 状态 | 证据与下一步 |
| --- | --- | --- |
| 屏幕刷新与滑动 | 桌面达标，曲库待收尾 | 桌面翻页（含解锁）630 个间隔 0 个超限，最慢 16.441 ms；曲库连续滑动 617 个间隔 2 个超限（16.867/17.039 ms），是相位重对齐的 0.2–0.4 ms 滑移，非整周期漏帧 |
| 解锁长帧 | 已修复 | 根因是缺字形（`retry_text`）把“只重画文字”升级成整层重建。r144 起该标志不再挡住廉价路径，解锁帧从 68–71 ms 降到一帧以内 |
| 开机走查曲库 | 已完成 | r143 缓存写卡片已用字节指纹，命中即跳过全卡走查，并从缓存直接恢复上次播放状态（实测 1.5 ms）。FAT 根目录 mtime 恒为 0，等长替换/子目录改名会漏检，需手动“重建曲库” |
| 布局变化时的整层重建 | 已知限制 | 切歌改日期行、换壁纸、改布局仍会整层重建 40–80 ms，属内容变化路径；要压到一帧内需把桌面图层按卡片分块缓存 |
| 手势节拍 | 已完成 | 手指按下/移动期间按面板节拍重绘，不再等下一个触摸事件；见[逐帧报告](hardware/frames-r142.md)改动前后对照 |
| HGL DMA | 实验完成，未启用 | [r140 探针](hardware/hgl-r140.md) 的整屏中转慢于直接绘制，复用图块另行评估 |
| 显示与触摸 | 已有真机验证 | [F26](hardware/drivers-r140.md#features) 有硬件双击与显示模式记录。亮屏响应、熄屏功耗和滑动帧间隔需要分别测量 |
| OTG 目录识别 | 待复核 | 按 [F01](hardware/drivers-r140.md#tests) 核对挂载路径，覆盖插入、拔出、同名目录以及播放中移除 |
| 其他驱动 | 按功能核验 | [r140 清单](hardware/drivers-r140.md) 记录 31 个场景与 32 个模块。模块加载情况不能单独证明用户功能生效 |

## r145 里程碑 · 系统底座（能长期用）

主题：让播放器能长期挂着用——卡死能自愈、能待机省电、充电有保护、时间可信、故障看得见。排序原则是**架构正确优先于功能面广**：先立四个底座子系统的接口与状态机，每个子系统只落一个可验收功能作为首个消费者。

| 子系统 | 职责 | r145 落地的首个功能 |
| --- | --- | --- |
| 系统事件 | 单一事件流（`events.log` + UI 告警），生产者为挂载、电源、看门狗、校时 | 卡只读原因、挂载失败、文件系统错误可见 |
| 挂载表 | 统一解析 `/proc/mounts` 与 `/tmp/mass_storage/*`，替代散落的 `sd_0` 硬编码 | 只读原因区分“主动保护”与“内核只读” |
| 电源状态机 | `Discharging/Charging/Full/ChargeLimited/UsbDacNoCharge`，输入 PMIC 状态、温度与 Type-C 协商结果 | 充电上限（阈值+回差+温度+拔线释放），默认关；供电协商可见（实际电压/限流/是否 PD）并据此设输入限流 |
| 生命周期 | 看门狗外部心跳、启动健康检查、深度待机（内核 mem）与 RTC 唤醒、RTC 回写与 NTP | 看门狗自恢复 + 深度待机 |

阶段划分（每阶段独立可真机验收、可回退）：**P0（已完成 2026-12-17）** 三模块接口与单测骨架，不动行为，并取证 Type-C 协商节点（`/sys/class/typec/port0`、`port0-partner`、`mp2731-charger` 的 `input_*` 与 `sdp_current_max`）；**P1（已完成 2026-12-17）** 故障可见；**P2（已完成 2026-12-17）** 看门狗（必须在待机之前）；**P3（已完成 2026-12-17）** 唤醒源矩阵与应用级浅待机；**P4（已完成 2026-12-17）** 充电上限、供电协商可见与校时；**P5（已完成 2026-12-18）** 浅待机改为硬件级深度待机（内核 `mem`），见下文。

验收口径：卡死注入 ≤30 s 自恢复且 ADB 始终可救；断电/待机/重启 20 次播放位置与队列零丢失；浅待机 8 h 掉电达标（先测基线再定）；断电重启时间误差 ≤2 s；上述故障均有 UI 提示与事件记录。

边界：DSD/DoP、AAC/ALAC、USB 导出、蓝牙接收、Wi-Fi 传歌、外接 USB DAC 与同轴不在本版；曲库详情页与索引也不在本版。

P0 交付（2026-12-17）：新增 `src/system/`，含 `event`（统一事件流与 3 秒合并窗口）、`mounts`（`/proc/mounts` 单一解析器，U 盘根补上原厂的 `/tmp/mass_storage/`，只读原因分“主动保护/内核只读”）、`power`（放电/充电/充满/限充/USB DAC 五态，限充阈值+3 点回差+温度上限）、`pd`（Type-C 协商只读，节点缺失降级为未知）。四个模块都没有调用方，宿主测试新增 20 条、总计 346 通过 / 24 忽略；交叉编译产物 sha256 `65ccb1c4d69ad769df136ed9e36574ba8fd268e6d4c86636fb3d26e936780e9d` 已上机，启动日志为 `1.0.0.145: normal scheduler`，曲库缓存命中 4628 首、挂载与翻页均正常。改完 `pd` 的布尔节点解析后重新交叉编译，产物哈希与改前完全一致，说明这四个模块没有进入二进制，本阶段确实没有改变运行行为。

插线实测（充满态）：`port0` 为 `power_role=source [sink]`、`data_role=host [device]`、`usb_power_delivery_revision=3`、`usb_typec_revision=1.2`、`power_operation_mode=default`；`port0-partner` 只有 `accessory_mode`、`identity`、`power`、`supports_usb_power_delivery=no`，没有 `usb_power_delivery/` 子目录；`fusb302-typec-source-power` 为 `online=1`、`voltage_now=5000000`、`current_max=0`、`status=Not charging`；`mp2731-charger` 为 `input_current_limited=2000000`、`input_voltage_settled=4920000`、`sdp_current_max=0`、`input_suspend=0`、`typec_power_role=sink`、`real_type=USB`、`temp=20`；`battery` 为 `capacity=100`、`status=Full`。结论：内核有 PD 能力但没有 PD 契约，输入固定在 2A；布尔节点输出 `yes`/`no` 而非 `1`/`0`，解析层两种都接受。P4 的供电协商联动以此为准，不假设能切换到 PDO/PPS。

P1 交付（2026-12-17）：把 `system::event` 与 `system::mounts` 接进三条真实路径。

- 挂载表：`main.rs` 的 `mounted_at`/`try_mount_card`/`card_sample`、`shelf::drives`、`peripherals::bus` 全部改走 `system::mounts`，`/proc/mounts` 只剩一处解析，卡的挂载点只在 `mounts::CARD_POINTS` 维护。设备上卡实际挂在 `/usr/data/mnt/sd_0`，`/data` 是指向 `/usr/data` 的符号链接，比对挂载点前仍先 canonicalize。
- 只读原因：`Table::ro_reason` 区分 `Guarded`（本机卡标识主动保护）与 `Kernel`（内核/文件系统给出），存储页在异常时多一行说明，正常可写不占位。
- 事件与告警：卡状态按边沿上报（2 秒采样，状态不变不重复写盘），`events.log` 只在新事件时落一行、时间写墙钟毫秒，合并进来的重复只累加内存里的次数；UI 在新记录出现时弹一次底部提示，正常挂载不提示。
- 曲库读不出来（已挂载但根目录不可读）记 `fs_error`，同一次故障只报一次；被取消的扫描不算故障。
- 验证：宿主 351 通过 / 24 忽略，新增 5 条（事件落盘与合并、卡状态边沿、只读原因、扫描失败边沿）。真机用受控手段把同一张卡依次改成「主动保护」与「内核只读」再恢复，`/usr/data/r3dev/events.log` 依次为 `card_ok` → `card_ro_guarded` → `card_ok` → `card_ro_kernel` → `card_ok`，卡已恢复 rw、`card-guard-v1` 已删除。交叉编译产物 sha256 `aefb285bf20dfa68544e192da6d947934b9f780ff604713293d1b96aa4bd9f9e`（7675232 字节）已上机，启动与运行日志没有 `phase … ms` 停顿。
- 已知限制：底部提示沿用既有绘制顺序，画在锁屏层之下，锁屏时看不到；解锁后正常，已注入一次上滑解锁并连拍三帧取证，胶囊显示「TF 卡只读 · 内核报告」。`/dev/fb0` 只能读出 691200 字节的一页，取证要连拍多帧再挑有提示的一帧。`fs_error` 只有代码路径与单测，尚未注入真实坏文件系统。本次未改渲染与输入调度，[r144 的满帧证据](hardware/frames-r144.md)仍然适用。

P2 交付（2026-12-17）：界面心跳 + 进程外看门狗。

- 心跳：新增 `system::watchdog`，界面线程每 2 秒把序号与当前页面交给系统工作线程，由它读 `/proc/uptime` 后原子替换 `/usr/data/r3dev/heartbeat`（先写 `.tmp` 再改名，守护脚本读不到半截文件）。判定只用开机时钟，校时改墙钟不会误判。
- 启动健康检查：启动时若心跳文件还在，说明上次没走正常退出，记一条 `watchdog beat_stale`（带上次 pid、uptime、seq、页面）；正常退出由 `Guard` 删掉心跳。
- 守护：[player-supervisor.sh](../r3dev/player-supervisor.sh) 部署为 `/usr/data/r3dev/r3player`（原厂启动包装固定从这个路径拉起，旧脚本备份为 `r3player.wrapper.bak`）。它每 2 秒看一次心跳：启动 20 秒后仍没有新心跳，或心跳超过 20 秒没更新，就 `kill -9` 重开。只重启播放器，不动 adbd，也不重启系统；收到 SIGTERM 正常退出仍交回原厂包装重启设备；连续 5 次“启动很快就退出”才放弃。
- 验证：`kill -STOP` 注入界面卡死，**23 秒**后自动恢复（新 pid 1698），期间与之后 ADB 均可用；`kill -9` 注入崩溃，**1 秒**后重开（新 pid 1768），系统没有重启（uptime 连续）。两次都在 `events.log` 留下 `watchdog beat_stale`，`supervisor.log` 记录 `hang`/`exit`/`start`，重启后 `first flip ok`、心跳 seq 从 1 重新开始。
- 副作用：部署播放器不再需要整机重启。以前 kill 掉播放器会触发原厂包装重启设备（要等 40–50 秒），现在 1 秒内重开。
- 未做与限制：`/dev/watchdog` 与 `/dev/watchdog0` 存在，但 `/sys/class/watchdog/watchdog0` 只有符号链接，没有 `state/timeout/identity`，也没有进程占用它；在确认超时之前不武装硬件看门狗——一旦超时会复位 SoC 并中断 ADB。`断电/待机/重启 20 次播放位置与队列零丢失` 与浅待机一起留给 P3。

P3 交付（2026-12-17）：唤醒源矩阵 + 应用级浅待机。

- 唤醒源矩阵：新增 `system::standby`，逐项读每台设备的 `power/wakeup`（这台内核没有 `/sys/class/wakeup`，缺失与 `disabled` 都不算唤醒源）。实测 enabled：电源键 `md-gpio-keys`、`10003000.rtc`、Goodix 触摸 `i2c-1/1-0014`、`fusb302`、`axp2101` 的 `ac`/`usb`/`axp_battery`、`mp2731-charger`、`battery`、SDIO `mmc0:0001:2`；`otg_new/usb1` 与 `ttyS0` 是 disabled。**TF 卡（mmc1）与耳机（earpods_adc）不是唤醒源**。启动时记一条 `power wake_ready` 带完整矩阵，缺电源键时改记 `wake_missing`。
- 内核 suspend 停用：两次受控试验写入 `/sys/power/state` 的 `freeze` 后系统都唤不回来——屏幕停在最后一帧、已注册的电源键与 RTC 闹钟都无效，只能长按电源重启；第二次已经做到完整静默（先熄屏给面板下电、arm 45 秒 RTC 闹钟、写待机标记防看门狗误杀），恢复后 USB gadget 能在主机侧重新枚举，但 `adbd` 报 protocol fault 并彻底掉线。修它属于改内核/驱动，超出本版边界，代码里不写 `/sys/power/state`。
- 应用级浅待机：设置 → 电池与关机 → 「浅待机」开关（默认开），关掉后完全不进待机、灯效回常规；进入条件为熄屏 + 无播放 + 无扫描 + 无无线输出 + 空闲 ≥ 120 秒；进入与退出各记一条 `standby_enter`/`standby_exit`，退出带唤醒源（`power_key`/`touch`），待机期间每 5 分钟记一条 `standby_sample`（电压/电流/容量）。插着 USB 不挡待机，但充电时进入只写“基线需放电测量”，不拿充电器侧电流冒充掉电。
- 验证：宿主 363 通过 / 24 忽略（新增 8 条：唤醒源解析与矩阵、门禁优先级、采样缺失值、8 小时折算边界，以及设置页“浅待机”开关存在且能切换）。交叉编译产物 sha256 `a43232c6f0fece93d1b0f983c723283fb953b31df46e03feaaa120703b081fa5`（7687520 字节）已上机：`first flip ok`、曲库 4628 首、`wake_ready` 矩阵齐全；熄屏 120 秒后 `standby_enter`，电源键灯 `led_pattern` 1→5（灭）、背光 0，按电源键后灯回 1、背光 41，并记到 `standby_exit power_key`；整机待机期间另有一次 `standby_exit touch`（2499 秒）。开关做过 A/B：`standby=0` 时熄屏 128 秒没有 `standby_enter`、灯保持 1，改回 1 后立刻 `standby_enter` 且灯转 5。另加 `standby_blocked`：熄屏够久却没进待机时按原因变化记一条，避免“为什么没进待机”只能靠猜。
- 掉电基线（2026-12-17 实测）：拔线待机 41.6 分钟，电池电压 4356→4347 mV，容量仍 100%。`axp_battery/current_now` 恒为 200 mA、`battery/current_now` 与 `battery/temp` 缺失——内核没有可用的放电电流节点，所以 **8 小时掉电不能用电流折算**；`浅待机 8 h 掉电达标` 需要拔线整夜实测，本轮不给结论，也不按 `8h≈100%` 这类充电器侧读数糊弄。
- 顺带修掉：待机时电源键灯原本保持常亮（`lamp_index` 在熄屏后仍给常亮模式），现在待机期间强制下发 `board::OFF`，退出待机立刻恢复灯效。
- 未做与限制：内核 suspend 未启用（实测唤不回来）；没有可用的放电电流节点，8 小时结论待整夜放电实测；`standby_sample` 只在待机期间产生，灭屏但未进待机没有单独基线；USB 掉线后 `adbd` 不会自愈（只在 suspend 试验里触发，正常路径未出现）。

P4 交付（2026-12-17）：充电上限、供电协商可见与校时。

- 充电上限（2026-12-18 复核修正）：新增 `system::charge`，复用 `power::Limiter` 的阈值、3 点回差与 45 ℃ 门限。**初版把 `charge_control_limit=0` 当停充是错的**：实测它只把 MP2731 充电电流压到驱动下限 320 mA（REG05h=0x80），REG04h 的 CHG_CONFIG 仍是 01（充电使能），同时把输入压到 100 mA；现在停充改走 `step_charging_enabled=0`（驱动映射到 REG04h CHG_CONFIG=00），并把旧版本遗留的 `charge_control_limit=0` 恢复到启动基线（3 A），因此停充时仍保持 2 A USB 输入。设置 → 通用 → 电池与关机新增「充电上限」三档（关闭/80%/90%，默认关闭）；每轮采样读回 `step_charging_enabled`，外部或驱动改动会重新收敛。电池页与页首标签会显示「已限充」。
- 充电上限取证（2026-12-18 复核后）：设备 `chargeLimit=2`（90%）、电量 100%，新二进制启动后 `step_charging_enabled=0`、`charge_control_limit=3000000`，debugfs regmap 读回 `REG04h=0x07`（CHG_CONFIG=00，充电关闭）、`REG00h=0x26`（输入 2 A）、`REG05h=0xc3`（充电电流上限 3 A），`events.log` 记 `charge_limit 90% · 电量 100% · 板温 22.0 ℃ · 到阈值`；把 `chargeLimit` 改成 0 重启后 `step_charging_enabled=1`、REG04h=0x17、REG00h=0x26、REG05h=0xc3，`events.log` 记 `charge_release 上限关闭 · 电量 100% · 板温 22.0 ℃ · 未设上限`；再恢复 `chargeLimit=2` 重启回到 REG04h=0x07。物理拔线释放/重插逻辑沿用原 `power::Limiter` 与单测，本轮未再次拔线。
- 充电上限未验证：电池从未满放到阈值以下时的净充电电流读数（当前满电，无法在不改动电池的情况下看降到 90% 时的电流曲线）。硬件关闭位 CHG_CONFIG=00 已用寄存器读回确认；低于阈值不充电是根据数据手册语义的推断，不再像初版那样拿 320 mA 当“已停充”。
- 供电协商可见：`system::pd` 接进电池采样线程，电池状态页新增「供电协商」「PD 契约」两行，协商结论变化时才记一条 `pd_change`。实测插线为 `SDP 4.92–4.98V 限流 2.00A`、PD 契约未建立；输入电压的 60 mV 抖动按 100 mV 归并，避免每 2 秒刷一条日志。
- 供电协商联动（2026-12-18 复核修正）：`pd::input_limit_target_ma()` 只在建立 PD 契约且对端声明电流时给出目标（夹在 0.5–3 A）。复核发现初版 `apply_input_limit()` 写的 `input_current_limited` 并不是按 mA 限流：实测写 1500000 会把 REG00h 压到 0x00（输入 100 mA）、REG05h 压到 0x80（320 mA），写 2000000 才恢复；在真实 PD 契约下会错误压断输入。现停用自动写节点，只保留目标计算与 PD 观测，等有可用控制节点与真实 PD 硬件再验证。
- 校时：新增 `system::clock`。手动设置时间不再只改播放器本地偏移，而是 `clock_settime` 设系统时钟、再用 `hwclock -u -w` 回写 RTC，记 `clock_set`；启动时用 `/sys/class/rtc/rtc0/since_epoch` 与系统时钟对差，按结果记 `clock_boot`/`clock_boot_drift`/`clock_rtc_invalid`；日期页右下角新增「网络校时」（`ntpdate -u -b -t 3 ntp.aliyun.com`），失败记 `clock_ntp_fail` 且不改时间。
- 校时真机取证：在日期页把时间加到 12:56:38 并确认，`events.log` 记 `clock_set 2026-12-17 12:56:38 · RTC 已回写`，`date -u`、`hwclock -u -r` 与 `rtc0/since_epoch` 三者一致；整机 `reboot` 后记 `clock_boot rtc 2026-12-17 12:55:31 · sys 2026-12-17 12:55:31 · 相差 +0 s`，断电重启时间没有回退，满足 ≤2 s 口径。无 Wi-Fi 时点「网络校时」按失败处理：`clock_ntp_fail ntpdate 退出 Some(1) name server cannot be used: Temporary failure in name resolution (-3)`，事件只留最后一句；成功路径本机没有网络，未验证。
- 定时唤醒不做（2026-12-17 决定）：里程碑原列的“定时唤醒”已从落地清单划掉。应用级浅待机不睡 SoC——进程仍在跑、每 5 分钟记一条 `standby_sample`——“唤醒”在本机等价于定时亮屏；RTC 闹钟只在 SoC 真睡眠时有效，而内核 suspend 实测唤不回来并已停用，所以不写 `wakealarm` 假装实现。退出待机仍只由电源键与触摸触发。
- 验证：宿主 378 通过 / 24 忽略（新增 15 条：限流阈值/回差/温度/拔线/读数缺失与事件文案、协商签名与输入限流目标、UTC 拆分与时间戳、工具错误裁剪、时钟页双按钮与校时动作）。交叉编译产物 sha256 `9db7678b35e946c91e24f078c2223c942eccfbfcaadc6bbb803bfe87e52de714`（7720296 字节）已上机，`clock_boot`、`wake_ready`、`pd_change`、`card_ok` 与曲库恢复正常。

内核 suspend 复核（2026-12-17）：对照原版固件后，P3 的结论要修正。

- 原版确实用内核 suspend：`vmlinux` 里有 `x1600 suspend prepare/begin/finish`、`suspend_stats`、`Suspending console(s)` 与 regulator 的 `suspend_mem_state`；`hiby_player` 里是 `PM: sleep → early suspend → sd0_msg → bt_suspend → PM: suspend → /sys/power/state → resume → bt_resume` 的完整序列，写入值在 rodata 里紧挨着报错串，就是 `mem`；前置动作见 [bt_suspend](../firmware/HiBy_R3PROII_1.6/rootfs/usr/bin/bt_suspend)（关蓝牙 rfkill、`rmmod aic8800_fdrv` 并留 `/run/aic8800_fdrv_suspended` 标记）。
- 按它的顺序复刻（先跑 `bt_suspend`，arm 90 秒 RTC 闹钟，再写 `mem`）：`write_at=1797517685 uptime=5559.60` → `returned_at=1797517726 uptime=5600.46 rc=0`。写入后 41 秒 write 正常返回，时间点与所 arm 的闹钟完全对上——**RTC 闹钟能唤醒 mem**，P3 那句“RTC 闹钟无效”只对 `freeze` 成立。`/sys/power/state` 实际是 `freeze standby mem`，内核里另有 `WARNING : unsupport pm suspend state`，P3 写 `freeze` 很可能走的就是这条未支持路径。
- 但唤醒后外设没回来：adb 由 device 变 offline 并持续 3 分钟（kill/restart adb server 无效），屏幕只有背光、内容全黑，按电源键仅点亮背光；长按电源 10 秒强制重启后一切正常（播放器自起、rfkill 全恢复、`clock_boot` 相差 0 s）。
- 结论：suspend 不是“唤不回来”，而是“唤醒后显示与 USB 恢复不完整”。原厂靠 `PM: early suspend`（面板与 fb 挂起）和 resume 后的外设重建补齐，本次只复刻了 `bt_suspend`，这部分没做。本版仍用应用级浅待机，代码不写 `/sys/power/state`。

- 第二轮（全流程复刻，成功）：脚本 `early（可选电源键熄屏）→ bt_suspend → arm 40 s RTC 闹钟 → 写 mem → 醒来先 dmesg 落盘 → 恢复背光 → 后台解绑重绑 UDC → 重启 adbd → ifconfig wlan0 down/up → kill 播放器重建画面 → bt_resume`。`write=1797519862` → `return=1797519903`，41 秒由闹钟唤醒，`rc=0`。dmesg 全链路齐全：`Freezing user space processes` → `Suspending console(s)` → `PM: suspend of devices complete after 109.439 msecs` → `post wakeup!` → `PM: resume of devices complete after 285.828 msecs` → `x1600 pm end!` → `Restarting tasks ... done`；恢复后 adb 自动回来、`wlan0` UP RUNNING、`bluetoothd` 正常、rfkill 全 1、TF 卡重新挂载、`clock_boot` 相差 0 s。
- 复刻中的三个硬点：① `fb0/blank` 这个 sysfs 节点读回为空、写它会卡死脚本，原厂走的是 `FBIOBLANK` ioctl（`(hgl_fb: W) fb has already suspended`），播放器 [panel_power.rs](../r3rust/player/src/platform/panel_power.rs) 已是这条路径；② UDC 解绑必须放后台子 shell，前台执行会被 USB 断开把脚本一起带走；③ `mmc0: Error resetting SDIO communications (-1)` 是 Wi-Fi 的 SDIO 没复位成功，靠 `ifconfig wlan0 down/up` 补。
- 残留问题：唤醒后播放器被 kill 重启时不会自己点屏（`backlight=0`），需要电源键；`/sys/power/state` 的 mem 在睡眠期间 `/proc/uptime` 仍连续计时，是否省电还要实测。本版代码仍未写 `/sys/power/state`，落地成“深度待机”要先解决唤醒后的点屏与计时口径。

内核 suspend 显示恢复找到根因（2026-12-18，已上机验证）：

- 反汇编 `soc_fb.ko`（`jzfb_blank`）：驱动里有一个“当前是否已点亮”的标志位（`par+4`），`FBIOBLANK(UNBLANK)` 在标志为 1 时**直接返回、什么都不做**。它只导入 `register_framebuffer`/`clk_*`/`cpm_*`，没有任何 PM 注册，所以休眠时 LCDC 状态丢失后只能靠这次 blank/unblank 状态机重建。
- `FBIOBLANK(UNBLANK)` 在标志为 0 时会走完整重初始化：`auto_calculate_pixel_clock` → `clk_prepare/clk_enable/clk_set_rate` → GPIO/LCDC 寄存器配置（按面板类型分支）→ 调 `pdata` 回调（偏移 0x98）→ 按命令表（`pdata+0x90/0x94`）逐条发送面板初始化序列 → 置标志为 1。
- 所以关键是**睡前必须先把屏幕真正熄掉**（`panel_power.rs` 的熄屏路径发 `FBIOBLANK(4)`，同时把该标志清 0）；如果只关背光直接睡，醒来标志仍是 1，`UNBLANK` 是空操作，画面永远黑。之前 v4/v7/v8 失败就是这个原因；v5b 能看到关机页面也印证了这一点。
- 最终验证（v9）：短按电源键熄屏（`bl=0 gesture=1`）→ `bt_suspend` → arm 40 s RTC 闹钟 → `echo mem` 正常返回 → 后台重绑 UDC + `wlan0 down/up` + `bt_resume` → 醒来 `bl=41`、唤醒后画面恢复（用户确认有画面）。`/sys/power/state` 里的 `standby` 会整机卡死（RTC 闹钟与电源键都唤不醒，只能长按电源重启），不要用。
- 产品化仍需处理：40 s 睡眠超过守护的 20 s 心跳门限，播放器会被重启（本次恢复靠新进程 `Fb::new` 的 UNBLANK 触发重建）；要保留播放状态就得在睡眠期间暂停/放宽心跳。代码目前仍不写 `/sys/power/state`；“定时唤醒不做”的决定不变。

P5 交付（2026-12-18）：应用级浅待机改为硬件级深度待机（内核 `mem`），设置项「浅待机」与门限不动。

- 进入睡眠：门限仍为熄屏 + 无播放 + 无扫描 + 无无线输出 + 空闲 ≥ 120 s。满足后先等 500 ms（让电源灯 OFF 与 `standby_enter` 落盘），确认面板已下电（`fb.panel.suspended()`；没下电就补一次 `FBIOBLANK(4)`，仍失败记 `standby_blocked panel_on` 不睡），再跑 `/usr/bin/bt_suspend` → 写 `/sys/power/state` 的 `mem`（阻塞到唤醒）。面板下电的前提见上文 jzfb 根因——睡前标志必须为 0。
- 醒来恢复：`system::standby::spawn_recovery()` 在后台线程重绑 UDC（`adb_demo` / `13500000.otg_new`，解绑 2 s 再绑）、按睡前 WiFi 状态恢复 Wi-Fi（见下文 2026-12-18 唤醒缺陷修复）、`/usr/bin/bt_resume`。屏幕保持熄灭（面板 Off/Doze、背光 0、`display.lit=false`），照常由电源键或触摸的下一次 `UNBLANK` 重初始化并点亮。`/sys/power/state` 的 `standby` 会整机卡死，代码只用 `mem`。
- 守护与睡眠标记：新增 `MARKER=/usr/data/r3dev/suspended`，写 `mem` 前落、醒来后延迟 1 s 再删（先让工作线程把新心跳写下去）；写 `mem` 失败立刻删。`player-supervisor.sh` 看到标记跳过判死，标记消失后再给 20 s 宽限；播放器启动先清遗留标记，避免守护永久不判死。醒来重置 `last_beat`、`activity`、`idle_since`，立即补心跳并重新计 120 s 空闲。
- 事件：进入仍记 `standby_enter`；醒来记 `standby_exit mem 待机{N}s`（N 为 `/proc/uptime` 差，内核在睡眠期间仍累加；`Instant` 不累加）。事件墙钟由单调时钟偏移换算；复核修正：`CLOCK_MONOTONIC` 在 mem 睡眠期间不累加，醒来后用 `event::resync(mono, wall)` 重算偏移，否则后续事件日志会落后一个睡眠时长。写失败记 `standby_fail`。
- 真机验证（2026-12-18）：① 注入短按熄屏（`bl=0 gesture=1`）→ 120 s 后自动写 mem，adb 断开；约 28 s 后物理短按电源键唤醒，屏幕恢复、背光 41，`events.log` 记 `standby_exit mem 待机28s`；醒来后 `wlan0` UP RUNNING、rfkill 全 state=1、`bluetoothd`/`bluealsa`/`brcm_patchram_plus` 在跑、`hci0` 存在、心跳新鲜。② 修复标记竞态后第二轮（`standby_exit mem 待机30s`）播放器 pid 3284 全程未变，守护没有误杀或重启。③ 双击唤醒（`wakeDouble=1`）用户实测可用。宿主 378 通过 / 24 忽略；交叉编译产物 sha256 `b391e6838e671e5e492953ca79739774d1c39b3dc3b23ca53b8551b8e7c93c80`（7720312 字节）。
- 待定位：用户反馈「醒来后有概率变得非常卡」。已修一个我方缺陷——`spawn_recovery` 线程从界面线程（nice -12）拉起却未降优先级，`bt_resume` 与它拉起的 `brcm_patchram_plus` 继承 -12，在单核上与界面同优先级抢 CPU；已在线程入口 `setpriority(…, 15)`（已部署验证，见下文）。其它可疑项等设备回来后抓 `top`/`loadavg`/`dmesg` 确认：`mmc0: Error resetting SDIO communications (-1)` 的 Wi-Fi 恢复是否彻底、`ifconfig wlan0 down/up` 与 `bt_resume` 期间的额外负载、唤醒后的 CPU 频率状态。

待机唤醒缺陷修复（2026-12-18，r145）：定位并修掉两类唤醒后卡顿/卡死来源，并补上触摸停响应的现场诊断。

- **Wi-Fi/SDIO 唤醒风暴（已定位、已修复）**：本机 Wi-Fi/BT 为 AP6212A（Broadcom BCM43438A1，SDIO，驱动 `cywdhd` = bcmdhd 1.363.125.19_infineon），开机默认 Wi-Fi 关闭（`wlan0` 无 IFF_UP，`/sys/class/net/wlan0/flags=0x1002`，开时为 `0x1003`，无 `wpa_supplicant`）。复现现场（12:28–12:30 自动 RTC 唤醒）：`dmesg` 被 128 行 `md_ingenic,mmc md_ingenic,mmc.0: …` 寄存器转储刷满，`top` 显示内核线程 `dhd_dpc` 状态 RW、98% CPU，loadavg 12.26→13.6，空闲内存仅 ~1.4 MB；`supervisor.log` 连续 `hang pid=21322 beat=3794 now=3820` → `restart after hang rc=137`（22496/22753/22809 每 ~24 s 被杀）；播放器主线程停在 `do_exit`(Z)、新进程卡在 `squashfs_read_data`(D)，屏幕停在旧帧、触摸全部无响应——与用户“醒来后非常卡/卡住”一致。触发条件：开机 Wi-Fi 关闭，第一次唤醒恢复脚本无条件 `ifconfig wlan0 up` 把 Wi-Fi 芯片上电（无 supplicant）；再进入 mem 待机时 `wlan0` 带 IFF_UP 跨睡眠，唤醒后 dhd 恢复失败：实测 `dmesg` 报 `md_ingenic,mmc.0: cmd5 state1 iflg00002245 status1F001942 clock200000` ×4、`sdioh_buffer_tofrom_bus: TX FAILED 81580020, addr=0x08000, pkt_len=64, ERR=-159`、`dhd_bcmsdh_send_buf: sdio error -1`、`dhdcdc_set_ioctl: failed w/status -5`、`wl_cfg80211_disconnect error (-5)`，接着就是寄存器转储与 dhd 空转。对照实验：Wi-Fi 关闭（flags 0x1002）跑 2 轮 `mem → RTC 唤醒`，`wlan0` 保持 0x1002、无转储、守护无 hang；Wi-Fi 开启（flags 0x1003）直接睡，唤醒后 100 行 md_ingenic/errors，load 2.0→2.7→3.0 持续爬升。
- 修复（`system/standby.rs`）：`suspend_radios()` 先记 `WLAN_WAS_UP = wlan_iface_up()`（解析 `/sys/class/net/wlan0/flags` 的 `IFF_UP` 位，0x1003/3 为真）；仅当为真时按原厂顺序调用 `/usr/bin/wifi_down.sh`（停 `wpa_supplicant`/`udhcpc`、`ifconfig wlan0 0.0.0.0/down`、`rfkill block wifi`），再跑 `bt_suspend`；`spawn_recovery()` 仅在 `WLAN_WAS_UP` 为真时于重绑 UDC 后调用 `/usr/bin/wifi_up.sh`（`rfkill unblock wifi`、`ifconfig wlan0 up`、`wpa_supplicant -B -i wlan0 -c /usr/data/wpa_supplicant.conf`、`udhcpc -i wlan0`），Wi-Fi 关闭时完全不碰 `wlan0`。此前版本无条件 `ifconfig wlan0 down/up` 是风暴的导火索，已删除。单测新增 `wlan_flags_only_treat_iff_up_as_enabled`（0x1003/3→true，0x1002/空/乱码→false），宿主 379 通过 / 24 忽略。
- Wi-Fi 开启闭环验证（真机，最终二进制 sha256 `47b5778648744b357c38ebd09fb0f5d3b80673e00ca0dc14313c74eb73e30926`，7724408 字节，已部署 `/usr/data/r3dev/r3player.bin` 并核对 sha256）：开 Wi-Fi（`wifi_on.sh`，flags 0x1003、supplicant 存在、连 `Xiaomi_7E8C`）→ 熄屏等 120 s 自动进待机（玩家 `suspend_radios` 自动 `wifi_down.sh`）→ +150 s RTC 闹钟唤醒 → 玩家 `spawn_recovery` 自动 `wifi_up.sh`。结果：唤醒后 `flags=0x1003`、`wpa_supplicant`(4298)/`udhcpc`(4364) 在跑、`operstate=up`，`dmesg` 为 `wl_bss_connect_done succeeded with a4:ba:70:55:ce:15` → `DHCP ACK`，无新的 `TX FAILED/sdio error/dhdcdc`；`supervisor.log` 记 `suspend pid=3191`/`resume pid=3191`，播放器 pid 3191 全程未变（seq 连续），`top` CPU 90% idle、无 dhd 空转；唤醒后按电源键亮屏→上滑解锁→点击：`ui-diag.log` 记 `wake ok=true lit=true panel=running`、`down 240,620 handled=true … drag=unlock`、`up … lock=498`、`down 200,300 handled=true … drag=app`、`up … drag=none`，心跳 `state=Clock`。Wi-Fi 关闭场景 2 轮同流程也通过（`wlan0` 保持 0x1002，`mmc` 仅有 bt_resume 的 4 行 `cmd5 state1` 探测输出）。测试结束后已用 `wifi_down.sh` 恢复设备默认的 Wi-Fi 关闭状态（flags 0x1002，无 supplicant/udhcpc）。
- 诊断落盘（为“唤醒后曲库列表卡住”未定论问题准备的现场取证）：播放器新增持久日志 `/usr/data/r3dev/ui-diag.log`（墙钟毫秒 + 行；启动时 >128 KB 清空；tmpfs `/tmp/r142-run.log` 重启即丢，不足以跨重启取证）。记录键：`start nice=…`、`wake ok=… lit=… panel=…`、`sleep gesture=… panel=…`、`touch_blocked`（面板 suspended 时被吞的触摸）、`touch_ignored`（路由 Ignore）、`down x,y handled=… lit=… panel=… lock=… route=… surf/detail/modal/sheet/input/drag=…`、`up …`、`guard_lit_suspended`、`flip_fail`。并加不变量守卫：主循环若发现 `display.lit && panel.suspended()` 每 2 s 自愈一次（重新 `wake_display`）并记 `guard_lit_suspended`。未改触摸/待机语义，仅观测与自愈。
- 曲库列表触摸冻结（未定论，待复现）：11:03 现场为 10:59:34 唤醒、10:59:47 Goodix System resume、10:59:58 心跳 `state=Settings`、11:03:16 `state=Library`，主线程 `S -12` 在 `poll_schedule_timeout`、CPU 83% idle、load 1.42（无 dhd 风暴），11:03:45/11:04:48/11:05:09 `/proc/interrupts` Goodix-TS 冻结 2904，11:06:39 起计数恢复且 `ev1.bin` 抓到真实触点并导航到设置页；当时 `dmesg` 无 Goodix 报错、无 suspend/resume 记录，驱动反汇编的 I2C 读错路径漏 `gtp_irq_enable` 只是理论可达、当时无对应日志。尚无法区分“Goodix 驱动/硬件停中断”“面板门限”“用户暂停触摸”。现靠 `ui-diag.log` 在下次真实复发时按 `down/up/touch_blocked/touch_ignored` 分层判定。

桌面与列表文字修复（2026-12-18，r145）：

- **桌面启动器文字全部消失（已修复）**：现象是解锁后的桌面只剩图标（听书/时钟/设置/音乐/文件管理）和圆点，图标下的中文标题一个都没有；曲库等其余页面文字正常。根因在 r144 引入的桌面缓存“廉价补字路径”：首次建层时异步字形还没就绪，`Deck::frame` 记下 `retry_text=true`；后续重试分支只调用 `refresh_cards`（重画 10/13 媒体卡）和 `Field::paint`（重画 12/14/17–20 的数值带），既没有重画桌面图标标题，也没有在补完后清掉 `retry_text`，于是标题带在缓存位图里永久留白。修复：① `Layer::refresh_labels` 把图标标题带从壁纸恢复后重画标题（含阴影），并纳入重试分支；② 把日期行、“今日聆听”、“睡眠定时/我喜欢/电池”等静态标签并入 `HomeApp::paint_value`，同时扩大 `Field` 捕获带覆盖这些文字，避免干净快照里缺字后在数值刷新时再次被擦掉；③ `Text` 增加 `pending_hits` 计数，`Field`/媒体卡/整层与补字分支都用调用前后差值判断缺字，不再受同帧其他区域缺字影响，补完即清 `retry_text/retry_fields`。真机验证：部署后解锁桌面五个图标下方标题全部显示，时钟页/曲库正常。
- **列表文字一块一块出现、快滑要等（已优化）**：① 新增 `Text::keep_pending_jobs()`，每帧绘制后只保留当前帧仍访问到的占位字形任务，快速滑动时已离开视口的旧行进任务直接从 deferred 队列丢弃，不再把新露出行的字拖到上百个旧字形之后；② `pump_async` 每帧最多发布字形 8→32，结果队列 24→48，减少字形按小批逐帧冒出的颗粒感；③ 字形线程 nice 15→5（仍低于音频 nice 0，高于后台写盘/扫描 15），滑动/惯性期间也能及时补字。真机验证：曲库内快速上滑到新的韩文/日文列表，松手后连拍帧中 7 行新字形均已显示完整。
- 验证：宿主 379 通过 / 24 忽略，另跑两条桌面补字忽略用例（`incomplete_rasterization_is_retried_without_a_new_generation`、`changing_digits_retry_without_rebuilding_static_cards`）通过；交叉编译产物 sha256 `83f82e7aee3fdc55a61aecc33a1b353e1e5cc6fcb39af1b3c1e0b30a490ad4d1`（7724408 字节）已上机，进程 pid 5268 稳定、无 panic、触摸与滚动正常。

列表滑动偶发卡屏修复（2026-12-18，r145）：深度定位曲库/列表快速滑动偶发卡顿与文字缺失，收敛界面热路径阻塞。

- **观察到的现象与定位**：曲库 Songs/Albums 快速滑动时偶发 30–300 ms 长帧；`ui-diag.log` 的 stall 行显示卡顿集中在 `list_ms` / `draw_ms`，部分帧 `drawcpu_ms` 仅 3–6 ms、`drawflt=0/0`、`gapflt=0/0`（线程未跑满 CPU、无页错误，属于睡眠阻塞）。此前已定位的根因与本轮新增修复如下：
  1. **UI 与后台线程通道优先级反转**：std mpsc 的 `try_send/try_recv` 在槽位竞争时自旋/`sched_yield`，单核上 nice -12 的界面线程会饿死 nice 5/15 的字体、封面、搜索、波形、蓝牙后台线程。新增 `ui_sync`：界面侧只用 `try_lock`，拿不到锁立即按空/满返回，后台侧才允许 Condvar 睡眠；已替换字形任务/结果、封面任务/结果、搜索、音频波形预览、蓝牙状态等通道。**过程中曾引入并修复一个致命回归**：`UiReceiver::try_recv/recv` 弹出元素后没有 `notify_one()`，字形结果队列满后后台 worker 永久睡眠，界面占位字形不再补齐，表现为列表文字大面积缺失；补上唤醒后截图中英文、数字、中文全部正常。
  2. **界面线程内存状态读取与回收**：新增 nice15 后台内存观察线程，读取 `/proc/meminfo` 的 MemAvailable 写入原子变量 `MEM_AVAILABLE_KB`；界面不再每秒同步读 `/proc/meminfo` 或在低内存时触发 `discard_transient`，回收加 1.5 s 无输入门限，避开滑动过程。`ui_diag` 落盘改为异步线程，界面热路径不再同步写 UBIFS。
  3. **界面热路径堆分配与分配器锁**：musl 全局分配器锁也会与 nice 5/15 后台线程形成优先级反转。逐项去掉滚动热路径分配：状态栏时钟/电量/音量改栈缓冲区（`clock_text`/`decimal_str`/静态字符串）；`draw_index` 改栈编码；`draw_albums`/`draw_group_rows`/`draw_mini` 复用 `draw_key/draw_name/draw_sub/draw_sample` 并预置 384 字节容量，`ellipsize_into` 写已有字符串；`row_text` 改固定环槽，所有槽位预置标题/副标题字符串容量，缺歌手时直接借用 `album_label()` 不再临时构造 String；歌曲行位图缓存与字符串池回收复用；封面缓存改 `Vec<ArtEntry>` + 固定哈希 + key/path 字符串池（请求/结果/淘汰/旧 epoch 均归还复用），去除 order VecDeque、pending HashSet、collect Vec 与 String clone；`pending_keys` 保留容量（`clear_pending_keys`/`take_pending_keys_into`，预分配 1024）避免 chrome 重建后 `mem::take` 归零导致滚动帧内 HashSet 扩容/分配；`pump_async` 逐条发布不再构造 batch Vec；`queue_async` 延迟队列满时置 `retry_sync` 请求后续帧重试，避免占位永久留白；歌曲行占位封面 6 种样式在首次进入曲库绘制时预生成。
  4. **启动预触页实验的回退**：排查中曾尝试 `Text::prefault` 触页所有 HashMap 以及启动预填 11 块歌曲行位图（约 1 MB），实测把 MemAvailable 从约 13–15 MB 压到 5–6 MB，测试探针自身的 `UxFrame` ring（约 3.1 MB 匿名页，wrapper 强制开启且不可修改）渐进触页会造成 tail 回收长帧，反而放大测试中的卡顿；已撤回 `prefault` 与行位图启动预填，只保留零分配修复与小块字符串/池预热。最终版本启动后 MemAvailable 约 8–15 MB（此前低到 5.6 MB）。
- **真机验证（最终二进制）**：交叉编译产物 sha256 `2c438e0ce77cb759da792586c9e8f0c35eaca2d939a9d72f968b54daf328bba0`，7,601,540 字节，已部署 `/usr/data/r3dev/r3player.bin` 并核对设备 sha256 一致；宿主 `cargo test --locked --bin r3player -- --test-threads=1` **379 passed / 0 failed / 24 ignored**。
  - 曲库 Songs 三轮（正常、nice0 CPU 抢占、再一轮 nice0），每轮 25 次真实上滑（`qa-evinj 240 450 240 250 110 5`，间隔 0.3 s）：
    - 正常：`frames=786 dur=12760ms gap_avg=16 gap_max=17 draw_max=1`，无 stall，MemAvailable 9,468 kB；
    - 抢占 1：`frames=809 dur=13133ms gap_avg=16 gap_max=16 draw_max=1`，无 stall，MemAvailable 10,256 kB；
    - 抢占 2：`frames=821 dur=13328ms gap_avg=16 gap_max=17 draw_max=2`，无 stall，MemAvailable 8,440 kB。
  - 专辑页 Albums 15 次快速滑动：`frames=491 dur=7971ms gap_avg=16 gap_max=16 draw_max=1`，无 stall，MemAvailable 7,676 kB；截图中 480×720 专辑网格封面、标题、歌手名完整。
  - 回归检查：Songs 顶部/滚动后截图文字与真实专辑封面完整，快速滑动停止后占位字形补齐；Albums 滚动后文字/封面完整；`/tmp/r142-run.log` 与 `supervisor.log` 无 panic，守护无 hang/误杀，pid 3860 稳定；测试后已清理设备上的临时抓屏文件和测试脚本，并切回歌曲页。
- **观察与推断边界**：本轮确认的是“界面线程通道自旋/分配器锁/同步读内存与写盘”造成的阻塞路径，最终版本在上述真机负载下全部达到 55–60 fps（gap 16–17 ms）且无 stall。未再做内核/驱动/刷新率/CPU 调频改动；wrapper 探针 `R3_UXPROBE=1` 与 `UxFrame` ring 行为保持原样，后续若在极低内存（MemAvailable <8 MB）下复测，应优先区分 tail 触页回收与 `list_ms` 内阻塞。

r145 全面复核（2026-12-18）：用户反馈「充电限额没起作用」，回查 r145 全部开发工作并修复以下问题。

- **充电上限失效（已修，最高优先级）**：根因是初版把 `charge_control_limit=0` 误当停充。`mp2731.ko` 反汇编与 debugfs regmap 对照确认：该节点只映射到充电电流上限字段（REG05h ICC，最低 320 mA），REG04h CHG_CONFIG 仍为 01；实测 `charge_control_limit=0` 时 REG04h=0x17、REG05h=0x80、输入 100 mA，电池仍以 320 mA 充电。真正的停充位是 REG04h bits5:4 CHG_CONFIG=00，驱动通过 `step_charging_enabled=0` 写入（`usb_otg` 控制 CHG_CONFIG=11）；在停充后再把 `charge_control_limit` 恢复到基线 3 A，可保持 REG00h=0x26（2 A 输入）且 REG04h=0x07（充电关闭）。改动：`system/charge.rs` 以 `ENABLE`（step_charging_enabled）为准、`LIMIT` 仅用于清理旧版本遗留的 0，并增加写后读回核对；`main.rs` 采样线程按 `ENABLE` 真实状态接管、每 2 s 读回并在外部改动时重新收敛；启动时发现旧版 `charge_control_limit=0` 会强制重写。设置页提示改为「不影响 USB 连接与 ADB」。
- **供电协商输入限流写错节点（已修）**：复核实测 `mp2731/input_current_limited` 写 1500000 会把输入压到 100 mA、充电压到 320 mA，并非 1.5 A 输入限流；初版 `pd::apply_input_limit()` 在真实 PD 契约下会误导控件。现停止自动写入，保留 PD 摘要、事件与 `input_limit_target_ma()` 纯函数；本机仍无 PD 硬件，不声明已验收联动。
- **事件环形缓冲满后停止落盘/提示（已修）**：`Sink::report` 用 `log.len() != before` 判断新记录，`Log` 到 256 条后 pop 最旧再 push，长度不变，导致第 257 条起不再写文件也不通知 UI。改为按 `ev.count == 1` 判断新记录，新增单测 `a_full_ring_still_reports_and_notifies_new_events`。
- **校时后事件时间戳漂移（已修）**：`events.log` 用启动时固定的 `wall-mono` 偏移；手动改时间、NTP 之后，以及 mem 睡眠醒来（CLOCK_MONOTONIC 暂停）后，事件墙钟会落后。新增 `event::resync(mono_ms, wall_ms)`，在手动校时成功、NTP 尝试结束、mem 唤醒后重算；另把新事件检查移出 `poller.refresh()` 的显示值变化条件，避免后台校时/充电/只读事件提示被吞，并过滤待机进出等周期性事件噪声；NTP 后清除旧 `clockOffset` 并立即刷新界面时钟，新增单测 `resync_moves_later_events_to_the_new_wall_clock`。
- **验证**：宿主 `cargo test --locked --bin r3player -- --test-threads=1` **381 passed / 0 failed / 24 ignored**；交叉编译产物 sha256 `58c5c4c34dd0982563f66d5fe2b97edbbb6667b1a1053a00142a137f347cd0c0`（7,605,652 字节）已部署并核对设备 sha256 一致；设备重启后播放器无 panic，触摸/桌面/设置页正常，测试后已卸载 `/tmp/dbg` 并清理 `/tmp/probe*.sh`、`/usr/data/r3dev/probe-charge*.txt`、抓屏 raw，`preferences-v1.txt` 恢复为原 `chargeLimit=2`。
- **观察与推断边界**：以上充电证据为实测寄存器读回与节点状态；「低于 90% 阈值不充」目前是寄存器关闭位 + 数据手册语义的推断，未做放电到阈值以下的净电流实测。此前 P5 记录的曲库触摸冻结现场本轮未复现，未改触摸驱动；宿主 USB 端口在唤醒排查中被复位过一次，最终通过用户重启设备重新枚举，根因不在播放器。

触摸中断冻结与自恢复（2026-12-18，r145）：

- **现场（a2223be，10:27–10:30 UTC）**：用户报告「系统里所有 APP 又卡了」，实为屏幕亮着但物理触摸无响应。观察：`Settings` 页面仍在显示；主进程 pid1956 心跳正常（`state=Settings`，seq 持续增长）；主线程 `poll_schedule_timeout`，各线程无高 CPU；`qa-evinj` 注入 `32 78` 可进入 app 并产生 `motion frames=24 gap_avg_ms=15 draw_max_ms=1 flip_max_ms=14`，但 `/proc/interrupts` 的 `102: 3811 GPIO 16 Goodix-TS` 在检查窗口不增长，`ui-diag.log` 最后真实触摸停在 10:27:59。结论：界面主循环、事件分发、注入 evdev 路径正常，停止的是 Goodix 物理触摸中断/输入。
- **硬件/驱动接口（本轮只读探明）**：Goodix 独占 i2c-1（`1-0014`），驱动目录 `/sys/bus/i2c/drivers/Goodix-TS`（`unbind`/`bind`），中断脚 PA16，复位脚 PA17，稳压 ALDO2；debugfs `/sys/kernel/debug/gpio` 可读 `gpio-16 ... in hi/lo`；`/dev/i2c-1` 读寄存器 `0x8140..0x8143` 实测返回 ASCII `967\0`。解绑/重绑触发驱动 remove/probe：dmesg 记 `GTP driver removing` → `Guitar reset` → `IC Version: 967_1060` → 重新 `input: goodix-ts`、`GTP works in interrupt mode.`，约 360 ms；驱动的 remove 未清理旧 `/proc/gt9xx_config`，probe 再次注册会打一次内核 `proc_dir_entry already registered` WARN，但不影响输入节点恢复，正常状态不再触发。
- **修复（未改内核/驱动）**：`main.rs` 新增后台 `touch-mon` 线程（nice 15，不占界面热路径），仅在亮屏、面板 Running 且触摸节点有效时工作：每 250 ms 读 `/proc/interrupts`；计数静止 ≥350 ms 且 debugfs 显示 PA16 持续为 `lo` 时请求复位；无触摸中断 ≥15 s 时每 15 s 经 `/dev/i2c-1` 读一次 Goodix 产品 ID，只有读失败/身份非法才判控制器失效并请求复位；健康空闲只读 4 字节 ID，不触发复位。界面线程收到请求或 evdev `read` 返回 `ENODEV/EIO/EBADF`（`touch_fd_lost`）时，解绑 Goodix-TS → 50 ms 后重绑 → 80 ms 后重开 `/dev/input/event1` 并恢复 `fds/touches/panel_fd`；重开会话/复位前清请求位，解绑失败 3 s 后重试；诊断记 `touch_recover start reason=gpio_low|i2c_dead|fd_lost low=...`、`touch_recover ok fd=...`。同时补齐上一轮复核发现的问题：深度待机写 `/sys/power/state` 的 `mem` 失败时，`suspend_radios()` 已关掉 Wi-Fi/BT，`Err` 分支补 `system::standby::spawn_recovery()` 恢复外设。
- **真机验证**：① 首版（仅空闲复位）在 pid12506 启动 15 s 后记 `touch_recover start reason=idle idle_ms=15231 irq=3930` → `touch_recover ok fd=6`，dmesg 完成 GTP remove/probe，用户确认物理触摸恢复；随后 IRQ 3934→4491，`ui-diag.log` 出现真实 `down/up`（Home→Library→Home），`motion frames=265 gap_avg_ms=16 gap_max_ms=16 draw_max_ms=7 flip_max_ms=13`。② 最终版改为后台探针 + I2C 存活判断，产物 sha256 `d4b9bceea57a6bcc334d52a0f9b86e758bcde7f78d46bdf3bf7e30dd16ab6648`（7,617,940 字节），设备 sha256 一致；pid16570 从 10:53 至 12:03 UTC 运行 >69 分钟，心跳 seq2102、state=Home，无 panic、无健康空闲误复位。③ 手动解绑/重绑模拟节点丢失：应用记 `touch_fd_lost err=19` → 3 s 后 `touch_recover start reason=fd_lost low=Some(false)` → `touch_recover ok fd=5`，之后用户确认物理触摸能点能滑；最终 IRQ 4551→6097，`ui-diag.log` 多条真实 `down/up`（route=Home），运动帧 `gap_avg_ms=15 gap_max_ms=16 draw_max_ms=2–10 flip_max_ms=14`。宿主 `cargo test --locked --bin r3player -- --test-threads=1` **381 passed / 0 failed / 24 ignored**；测试后清理设备 `/usr/data/r3dev/fbnow.raw`、`/tmp/touchprobe`、`/tmp/dbgfs`。
- **观察与推断边界**：观察是「UI/心跳/注入输入正常而 Goodix IRQ 计数停住、物理触摸无效」，以及「解绑/重绑并重开 event 节点后物理触摸恢复」；冻结瞬间未抓到 PA16 电平，Goodix 驱动/控制器为何停止中断仍未定论（不改驱动，采用用户态检测 + 驱动重绑自恢复）。中间版曾在每段空闲后无条件复位，因健康空闲也会重绑并产生驱动 WARN，最终版已改为 GPIO 低电平或 I2C 产品 ID 探针失败才复位。
- **第二轮复核（r145，12:20–12:31 UTC）**：在 `fe47e57..9dfa681` 基础上继续静态复核发现并修复 5 处：① `main.rs` 充电解除限流的遗留清理：原逻辑每轮读回 `applied`，若恢复 `charge_control_limit` 失败但 `step_charging_enabled=1` 已成功，下一轮 `decide` 返回 `None`，LIMIT 永久停在旧版 0（320 mA/输入 100 mA）；新增条件 `want==None && applied==Some(false) && read()==Some(0)` 时补发 `set(false, release_ua)`。② `standby.rs` 深度待机前 `suspend_radios()` 改为返回 `bool`，Wi-Fi down 后最多等 6×40 ms 复查 `wlan0` 仍 `IFF_UP` 则返回 false 并跳过 `BT_SUSPEND`；`main.rs` 收到 false 时不写 `mem`，记 `standby_blocked wlan_down_failed` 并 `spawn_wifi_up()` 恢复 Wi-Fi。③ 输入读取 256 次上限从 `if ux_input && reads > 256` 改为无条件 `if reads > 256`，生产 wrapper 未设 `R3_UXINPUT` 时也受保护。④ 熄屏/非亮屏分支清 `TOUCH_REQ`，避免残留复位请求在唤醒时误触发重绑。⑤ `clock.rs` NTP 已改系统时间但 RTC 回写失败时事件文案改为明确指出「系统时间已更新，但 RTC 回写失败」。
- **第二轮真机验证**：宿主测试 **381 passed / 0 failed / 24 ignored**；交叉产物 `r3rust/out/r3player` 7,622,036 字节，sha256 `82d3e676ccd0413d17cafe74eafd3462ad4b8b6d59ad2436d10a37f5bbde1afa`，部署后设备 sha256 一致。充电路径实测：临时将 `chargeLimit` 置 0 重启使驱动处于解除限流态后，手工写 `charge_control_limit=0`，4 s 内自动恢复为 `3000000`、`step_charging_enabled=1`，events 记 `charge_release`；恢复 `chargeLimit=2` 重启后电量 99% 触发 `charge_limit`，`step_charging_enabled=0`、`charge_control_limit=3000000`，原偏好已按备份恢复。最终进程 pid16837：用户确认物理触摸「正常，能点能滑」，IRQ 10300→10526，`ui-diag.log` 记真实 `down/up`（Home→Library→NowPlaying），运动帧 `gap_avg_ms=15 gap_max_ms=16 draw_max_ms=14 flip_max_ms=15`，`touch_recover=0`、`touch_fd_lost=0`，debugfs 已挂载；亮屏空闲 >30 s 心跳正常且未误复位。测试中的受控 kill/重启触发了启动健康检查 `watchdog beat_stale`，属预期记录。
- **观察与推断边界（第二轮）**：充电遗留清理重试、充电上限恢复、最终版物理触摸均为真机观察；Wi-Fi 未 down 成功时取消 mem 的路径只做了代码核对，未在真机做故障注入；输入 256 上限与 NTP 文案经静态复核与宿主测试，未在设备单独构造对应故障。
- **第三轮全面复核（12:32–12:55 UTC，覆盖已实现功能）**：分系统底座、设置/偏好、播放/音频、曲库/媒体、UI 热路径/输入五区审查并验证修复：① 电源：`charge_control_limit` 只要与基线不符即按当前目标补恢复（含停充态）；温度读数接受到 150℃ 不再把过温过滤成未知；已 armed 限流后电量读数缺失按可充电释放（高温仍优先限流）；有省电关机或睡眠定时挂起时不进入 mem，避免单调时钟停走导致定时永不触发。② 校时/事件/日志：NTP 返回值区分校时失败与“时间已更新但 RTC 回写失败”，仅成功改时清 `clockOffset`；手动设时成功后才清偏移；UI 用 `events_since` 遍历新记录，安静事件不再吞掉此前故障提示；`watchdog` 正常退出用锁与关闭标志阻止排队 Beat 删后重写；恢复备份同步亮度并写回偏好。③ 媒体/音频：CUE 起点按毫秒 seek（`SeekRequest::new_ms`/`frame_at`），消除整秒截断播放上一轨尾音；`pending_seek` 仅在失败/结束或 30 s 兜底放弃，避免大 MP3 建索引丢弃 CUE/断点 seek；APE 仅接受 16/24-bit；流式/RF64 WAV 的 data 长度按文件尾修正；MP3 索引跳过多 ID3、用索引首帧同步声道、逐帧声道切换时转换为输出声道、收尾刷出尾部 PCM；蓝牙 `info` 单次失败先 250 ms 重试一次再判断开。④ 曲库/封面/状态：无缓存启动不再提前 `take()` `saved_state`，扫描后可恢复断点/队列；`publish_scan` 同步刷新当前曲目标题/歌手/ext/art_key；`stop_playback` 清 `restored/resume_sec/pending_seek/seek_hold`；FLAC/ID3 图片长度全部 checked 防 32 位回绕 panic/死循环；JPEG 解码前按缩放输出尺寸拦截超大图；CUE 专辑字段写缓存前清制表符/换行。⑤ UI：首页大卡片占位字形不再写已刷新 stamp；含占位字的桌面/页面快照不固化（`Deck::ready` 含重试标志）；输入法滑入动画命中按逻辑坐标换算；控制中心 iPod/转轮切换落盘；取消面板关闭手势保留 `sheet_bottom`。宿主测试 **384 passed / 0 failed / 24 ignored**；交叉产物 7,626,136 字节，sha256 `2c1c4e9768acedf601354aaa916e84ea1b2deea7cb63ebdae377d1a7f0fe2241`，部署设备 sha256 一致，pid24796 启动后心跳正常、充电上限 80% 且满电保持 `step_charging_enabled=0`/LIMIT=3A，用户触摸后 `ui-diag.log` 记 `up` 与运动帧 `frames=60 gap_avg_ms=15 gap_max_ms=16 draw_max_ms=5 flip_max_ms=14`。
- **第三轮未改动/待确认项裁决与第四轮（13:00–13:08 UTC）**：按用户 2026-12-18 裁决：① 时钟“恢复系统时间”按钮已移除，日期页底部整条为“网络校时”；② 电量统计页查看方式/日期/小时随 `prefs1` 的 `+day/+hour/+share` 行持久化，切换/拖动释放时落盘；③ 文件夹页搜索按“先不动”保留只过滤目录的现有语义；④ 4 MiB 枚举预算上限按“暂时不会达到、问题计入文档”保留为已知限制，不修改降级策略；⑤ 时区列表滚动上限改为 `48*78-566=3178` 消除底部多 50px 空白，USB 分段按绘制边界精确命中，壁纸九宫格仅在实际缩略图 101×91 区域内命中；⑥ USB DAC 已枚举时按“不充电”供电状态处理并禁用充电上限：`power::next` 在 `dac` 分支先释放 limiter，主循环采样 `plugged && bus.dac` 时跳过 `charge::decide` 并释放已有限流，设备状态显示“USB DAC 不充电”；⑦ 系统只有一个 TF 卡槽，`MOUNT_POINT` 只认首个历史挂载点无需改动。宿主测试 **385 passed / 0 failed / 24 ignored**；交叉产物 7,626,136 字节，sha256 `f5bb433eefcb9357982f14f1e26c05ec7535715dce1395035ebbfcc6b776c2ff`，部署后设备 sha256 一致，pid30504 启动心跳正常，满电 99%、上限 80% 时保持 `step_charging_enabled=0`、`charge_control_limit=3000000`。真机未连接 USB DAC 验证该分支，USB DAC 路径依据单元测试与代码审查，UI/持久化改动依据宿主测试，待实际交互确认。
- **第五轮：使用数下后 APP 页面卡顿/无响应（已定位并修复，待真机复验）**：用户反馈第四轮版本稍微用几下后页面卡住或很慢，且 ADB 当前未连接无法抓现场。静态复核确认是第三轮“含占位字形不固化快照”引入的无节流重画环：① `render_home_snapshot` 遇缺字直接返回且保持 `home_snap=None`，`Shell::draw` 预热条件 `home_snap.is_none()` 无时间/代次门限，停在任何 APP 页面的空闲帧都会重画整张桌面（~40–70ms）；② `cache_snapshot(Library)` 跳过缓存后没有记录失败状态，Home 空闲时 `last_frame_for(Library).is_none()` 条件每帧重画整页曲库；③ 转场底图分支 `home_snap.is_none()` 也会逐帧重画；④ 首页 `Deck::frame` 在 `retry_text/retry_fields` 为真时每帧重画卡片与文字，字形后台线程在单核上被挤占，进一步拖长缺字窗口。修复：桌面快照即使含占位字也先保留并记录 `home_snap_pending`/`home_retry_gen`，只在字形代次变化且间隔 ≥150ms 后重建一次（或失效/缺失时重建）；`cache_snapshot` 记录失败路由与代次到 `snap_retry`，同代次不重复整页绘制；`Deck` 的缺字重绘按字形代次变化立即触发、无代次变化时限流 120ms。宿主测试 **385 passed / 0 failed / 24 ignored**；交叉编译产物 7,626,136 字节，sha256 `2762a0d7352c9bb973ef00e024b3348d11d922030cd540df9f7ed3dfb968e8ef`。该产物尚未部署/真机验证（`adb devices` 无设备），需上机确认交互与长时页面切换。

### r145 融合复核 · 以 4a57dbb 为基线

卡住时先区分两个现象。若输入已改变页面状态，画面仍停在旧内容，检查前台是否重放了静帧。若空闲时反复绘制整页，检查待补字的快照和重试时钟。两条路径可以独立触发。

- 保留 `4a57dbb` 的渲染逻辑并加入本地用例后，低内存下设置滑动、曲库切页均复现旧画面。默认跳过的 `changing_digits_retry_without_rebuilding_static_cards` 和 `incomplete_rasterization_is_retried_without_a_new_generation` 也失败，测试推进了绘制时间，但补字读取的宿主时间未变。
- 融合后，前台绘制不再依赖桌面图层是否就绪。桌面补字使用当前帧时间，同一内容、同一字形代次等待 120 ms。转场缺底图时立即生成，已有底图留到空闲再补。空闲快照重试至少相隔 150 ms，队列清空且代次未变时最多再试一次。
- 第一版实测发现回收桌面图层后，返回桌面和点击应用时反复绘制图标。第二版只复用完整亮底图中的静止应用图标，按压反馈、时钟和小组件仍实时绘制。120 像素原尺寸图块按行裁剪混合，像素测试覆盖透明度、裁剪、行跨度和动态表盘。
- 宿主关闭异步字形并包含默认跳过的用例，416 项全部通过。开启异步字形后，含 `snapshot_library_and_home_settle_with_the_font_worker` 的 5 项回归连续 20 轮通过。MIPS 交叉编译通过。第二版程序、设备文件和运行进程的 SHA-256 均为 `cee18aed64caed5cd412ef47e69c261ef9a04fddb4bdde9a40ad39a041e0d81d`。

#### 真机回归与未达标间隔（2026-12-18）

暂停播放，曲库 4628 首。先解锁、进入设置和关于本机、滚动并侧滑返回，再进入曲库和专辑。临时占用内存使 MemAvailable 降至 8384 KiB，4 秒后回升至 11260 KiB。此后重复 5 轮「专辑 → 歌曲 → 桌面 → 设置 → 通用 → 侧滑回设置 → 桌面 → 音乐」，40 次均通过屏幕内容核对。曲库静置 5.02 秒，进程用户态和内核态合计增加 10 个时钟节拍。最后上下滚动歌曲列表，确认画面变化并释放临时占用。测试期间无异常重启，未复现前台冻结。

启动后 110 秒导出 1732 帧，全部翻页成功，采样容量未溢出。仅统计相邻两行同一手势且两行 `gesture_phase` 都在 1–4 的 `flip_mono_us` 差值。1570 个间隔中 5 个超过 55 fps 预算（微秒数乘 55 大于 1000000），7 个超过 60 fps 预算。**冻结回归通过，逐帧性能仍未达标。** 本轮不覆盖播放负载和长时使用。

| 动作 | gesture_id | seq | 间隔 µs | 绘制 µs | 翻页调用 µs |
| --- | ---: | ---: | ---: | ---: | ---: |
| 首次解锁 | 1 | 63 | 32458 | 17025 | 15140 |
| 首次打开设置 | 2 | 76 | 32488 | 14176 | 6844 |
| 打开关于本机 | 4 | 130 | 32480 | 16698 | 13003 |
| 回收后返回桌面 | 40 | 1212 | 19600 | 1823 | 17443 |
| 回收后进入通用 | 50 | 1472 | 19296 | 7074 | 11888 |

#### r145 手势长帧复核与候选补丁

复核基线 `b19d62a` 的本地原始记录 `r3rust/out/r145-merged-v2/device/frames.csv`（SHA-256 `fd1d85a2652324628c1fd91063f8318c49e0a1fc468b64f09e21ba8dff6f4972`）。按上面的相邻行规则复算为 1570 段，55 fps 超限 5 段，60 fps 另有 seq 46、113，分别为 17321、17165 µs。下表按本帧 `pan_start_us` 拆分上次翻页返回至本次返回的实测间隔，单位 µs。预取包含在进入下一轮前的时间内，不能重复相加。

| seq | 翻页前 + 调用内 | 证据及判断 |
| ---: | ---: | --- |
| 63 | 17318 + 15140 | 绘制墙钟/线程 CPU 为 17025/17023。seq 45 在 10236 ms 抬手，10528 ms 时 320 ms 的整数 ease_out 已取到 1024，锁层归零，首次从底图切回实时桌面和状态栏。现有列无法区分卡片刷新、文字或其他子项。 |
| 76 | 25644 + 6844 | seq 75 翻页后预取设置快照 11104，下一轮绘制 14176，线程 CPU 4038，字形任务 24。预取和绘制叠加错过一周期，约 10 ms 的墙钟与 CPU 差值不能直接归因于字形线程。 |
| 130 | 19477 + 13003 | 抬手输入阶段 2481，绘制 16698，线程 CPU 12898。设置页首次生成目标页全屏图，字形任务 70。原路径还会在转场首帧读取 /proc，未单独计时。 |
| 1212、1472 | 2157 + 17443、7408 + 11888 | 两次都提前进入同步翻页，调用线程 CPU 仅 99、101。随后一段为 12902、13193，两段合计 32502、32489，接近两个 16234 µs 周期。符合返回时间抖动，无法由应用时间戳判断实际扫描或内核唤醒原因。两段超限照计。 |

候选沿用亮屏无输入的空闲入口。全锁屏时，已到期的隐藏表盘不会阻止预热。内存至少 12 MiB 时按桌面内容签名更新已就绪的旧图层，另一次空闲再按原补字节流重试设置快照。卡片数值变化时跳过已完整的图标标题。设置首页和锁屏预热复用原字形线程，关于页最多同时预投 4 个字形任务，系统采样移至转场后首次实时重绘。前台实时绘制、低内存回收、翻页同步及原始时间戳口径保持不变。

隔离验证使用 `b19d62a` 加本次 7 个 Rust 文件，Linux 宿主全新构建，关闭异步字形并包含默认跳过项，419/419 通过。开启异步后 `snapshot` 过滤的 7 项连续 20 轮通过。MIPS release 交叉编译通过，SHA-256 `2e28bbcce589c8f91e7cd2bcee963ea95cf69e03f1ad1f43df62b8252dbc75a1`。含其他未提交改动的工作区另跑 418/419，唯一失败为 `cover_sheet_contains_all_default_cells`，图集实长 3644860 字节，断言要求 2032128 字节。未修改该资源。

复测需从冷启动开始，按原暂停脚本重复解锁、设置、关于、低内存切换和列表滚动。核对解锁首个实时帧、设置的 `prev_prefetch_us`、关于的 `glyph_jobs` 与首个实时采样帧，避免把开销挪到下一帧。保留全部超限及相邻间隔，另测播放负载。**候选尚未完成真机逐帧验收。**

## 下一次提交前
1. 在同一份源码上更新版本，跑宿主测试和受影响的页面预览。确认新增的资源、锁文件、测试或本地依赖都能被 Git 收录。
2. 交叉编译后记录程序指纹。涉及硬件行为的改动按[调试指南](guides/device.md)验证，并核对重启后的 ADB 和播放器进程。
3. 涉及渲染或音频调度时，保留所有有效轮次和超限记录。对中途停播、采样截断等情况注明排除原因。
4. 更新本表，链接到带版本号的报告。只有实测条件满足对应门槛时才标为通过。
