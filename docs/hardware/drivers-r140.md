# R3 Pro II 驱动适配与验收基线

2026-12-16 · 自研播放器 1.0.0.140 · 海贝原厂 1.6 · Linux 4.4.94+ · MIPS

**原厂目录的 32 个可加载模块全部已加载。** 当前缺口集中在播放器如何调用驱动、协调设备状态和处理异常。最先可以修复的是 OTG 挂载路径遗漏。最值得做对照实验的是界面 DMA 搬运和暂停后的整机待机。

[文档目录](../README.md) · [开发看板](../DEV-BOARD.md) · [r141 验收](frames-r141.md) · [开发顺序](#plan) · [31 项功能](#features) · [复现与验收](#tests) · [32 个模块](#modules) · [证据和源码](#evidence)

## 范围和读法

- **版本边界**　这是 r140 的历史快照。以运行进程的二进制哈希核对版本，路径和符号均指该版。对比新版时请先核对版本差异。
- **证据边界**　本轮在已连接的真机上只读核查，结合原厂配置、模块反汇编、应用源码与离线用例。没有切换 USB、改充电参数、进入整机休眠、启用看门狗或试播。此前真机数据单独注明。
- **计数口径**　功能按用户场景统计，一项可涉及多个驱动。模块按文件名去重，内核内置驱动和用户态服务另列。模块已加载、节点可写、配置存在均不能单独证明功能生效。
- **状态口径**　已接通表示存在实际操作路径。部分接通表示仅覆盖部分场景。仅有设置表示保存偏好或演示结果，未完成实际切换。未接通表示没找到 r140 对应应用路径。待验证表示证据不足。其余两类分别标明空接口和由底层复用的能力。
- **更新方式**　保留本页原始结论。后续在开发看板或版本验收报告中沿用下方编号，记录版本、外设、操作、预期、实际结果、证据与回退结果。优先级和开发次序均为建议。

<a id="plan"></a>

## 建议开发顺序

| 阶段 | 范围 | 通过条件 |
|---|---|---|
| 1　存储与恢复 | F01–02、F29 | 两处一致识别原厂挂载点，拔盘不崩溃，故障卡保持只读。先验证故障记录和恢复路径，再启用硬件看门狗。 |
| 2　显示性能 | F25–26 | 同一首歌播放期间对比 CPU 与 DMA，逐帧验收 55 fps，保留 CPU 回退。 |
| 3　待机与充电 | F19–24 | 暂停后可可靠唤醒，播放中不误休眠。单独校验充电保持、恢复和拔线。 |
| 4　本机与数字音频 | F07–13 | 先打通 DSD64，验证模式切换、限音和静音，再扩展采样率、同轴和 DRE。 |
| 5　USB | F03–06、F21 | 分开验证连接电脑做声卡、外接声卡和导出存储。切换失败或拔线后 ADB 可恢复。 |
| 6　蓝牙 | F14–16 | 核对实际协商编码，验证收发切换、音量、断连暂停和重连。 |
| 7　网络与时间 | F17–18、F23 | 传歌服务可关闭，播放服务不抢占输出，校时重启后不重复偏移。 |
| 8　升级 | F30 | 更新校验失败和新版本启动异常均能回退，保留调试入口。 |

<a id="features"></a>

## 31 项功能与待办

已接通 4 · 部分接通 9 · 仅有设置 6 · 未接通 7 · 待验证 3 · 无有效接口 1 · 底层复用 1。

### 存储与 USB

| 编号与功能 | 状态与建议优先级 | r140 证据与缺口 | 下一步与验收 |
|---|---|---|---|
| **F01　OTG U 盘识别**<br>usb-storage、mdev | 部分接通 · 优先 | 文件管理可浏览已识别挂载点并播放单个文件。原厂插入脚本使用 `/tmp/mass_storage/$MDEV`，文件管理和 USB 状态页均漏掉此路径。当前只保留一个 USB 挂载点。 [E01](#e01) | 统一解析挂载表，按设备号和真实挂载点验证，支持多分区与安全弹出。验证播放中拔盘。 |
| **F02　TF 卡保护与热插拔**<br>soc_msc、vfat、exfat | 部分接通 · 优先 | 已有自动挂载、扫描、按卡只读保护及异常目录防护。本次 mmcblk0p1 以 ro 挂载。尚缺面向用户的只读原因、文件系统错误及导出前检查。 [E01](#e01) | 区分主动保护和内核只读，故障卡默认禁止写入导出。测试时用备用卡。 |
| **F03　USB 角色选择**<br>FUSB302B、Type-C、OTG 控制器 | 仅有设置 · 优先 | 可读取主机、设备、连接功能和电压。设置里自动、设备、OTG 只保存偏好。当前是 device、sink，UDC 为 high-speed。 [E02](#e02) | 建立统一 USB 状态管理，含拔线、切换失败、超时回退和 ADB 恢复。主机态不能指望同一口继续 USB ADB。 |
| **F04　连接电脑传歌**<br>mass_storage、configfs、UDC | 仅有设置 · 优先 | 原厂有导出脚本，当前只绑定 ffs.adb。菜单选择文件传输不会把 TF 卡交给电脑。 [E02](#e02) | 先只读导出备用卡。确认本地无打开文件且卸载成功后再独占导出，安全弹出后重挂和增量扫描。验证复合 ADB。 |
| **F05　USB DAC 输入与反馈**<br>uac_sa、HID、dynamic_feedback | 仅有设置 · 优先 | 可把播放器做成电脑或手机的 USB 声卡。内核有 UAC 功能及反馈属性，原厂脚本含音频和 HID。r140 没有枚举、收流、送 DAC 或反馈切换。 [E02](#e02) | 先跑通 UAC2 双声道 PCM、切采样率与拔线静音，再测反馈、媒体键和 ADB 并存。不要直接运行会拆卸 configfs 的原厂脚本。 |
| **F06　外接 USB 解码器**<br>snd-usb-audio、Type-C Host | 未接通 · 下一步 | 原厂可把数字音频送到小尾巴。r140 的正式输出是本机或蓝牙，未按外设枚举、协商 PCM 和处理断连。 [E02](#e02) | 动态选择外部声卡，先验证 PCM、数字限音和断开暂停，再测 DoP 与 Native。不能硬编码原厂卡号。 |

### 音频

| 编号与功能 | 状态与建议优先级 | r140 证据与缺口 | 下一步与验收 |
|---|---|---|---|
| **F07　本机 DSD 与 DoP**<br>双 CS43198、HBC3000、板级声卡、soc_aic | 仅有设置 · 优先 | 板级存在 `DOP_EN` 和 DSD 回调。原厂模拟输出的三种 DSD 策略均映射 dop。r140 启动将 `DOP_EN` 置零，DSD 页面仅演示，未扫描 DSF、DFF。 [E03](#e03) | 先实现 DSF 解析和 DSD64，验证实际位流、双 DAC 状态、跳转与切回 PCM。逐级验证 DSD128/256，分清直通和转 PCM。 |
| **F08　同轴数字输出**<br>S/PDIF、HBC3000、Output Port Switch | 仅有设置 · 下一步 | 原厂端口配置及声卡切换分支均存在。r140 只允许模拟端口 1、2、3、7。设备只看到 `pcmC0D0p`，不能按配置假定存在第二个 PCM 节点。 [E03](#e03) | 先用外接接收机确认 44.1/48/96/192 kHz 锁定和切换。原厂同轴 DSD64 走 DoP，更高档转 PCM。 |
| **F09　DAC 的 DRE_EN**<br>codec_cs43198_dual | 待验证 · 下一步 | 反汇编确认有实际写寄存器的路径。r140 首次初始化写 0，未做用户可选和双芯片状态验证。不能据此判断听感或保证提升。 [E04](#e04) | 查清与滤波、NOS、音量的关系，再测双芯片回读、底噪和失真。保留现有默认值。 |
| **F10　Mute Output 与 Soft Mute**<br>codec_cs43198_dual | 无有效接口 · 不单做 | 两个混音器写回调都直接返回，DAI 数字静音回调也相同。控件存在不代表硬件静音生效。 [E04](#e04) | 沿用软件淡入淡出、双 DAC 衰减和路由保护。不要将这两项做成用户开关或安全兜底。 |
| **F11　模拟音频与插孔切换**<br>sa_sound_switch、soc_adc、双 DAC、板级声卡 | 已接通 · 维持 | 3.5 和 4.4 的 PO、LO 都有路由。双插默认 4.4，可改优先口。支持拔出暂停、LO 固定电平、增益与左右 DAC 检查。LO 由软件确认，非独立插孔检测。 [E04](#e04) | 补上分插口的音量记忆和警告策略评审。原厂索引不能直接套到本机软件增益。线路实际电压仍需仪器验证。 |
| **F12　PCM、NOS、数字滤波**<br>soc_aic、HBC3000、codec_cs43198_dual | 已接通 · 维持 | 已接本机 16/24 位 PCM、四档滤波及 NOS，读取双芯片状态。原厂标称 PCM 384 kHz，图示 EQ 的软件边界为 192 kHz。 [E03](#e03) | 另验 352.8/384 kHz 实际协商值、连续播放和欠载。配置中更高数字不能直接当规格。 |
| **F13　本地格式与播放处理**<br>用户态解码、ALSA | 部分接通 · 下一步 | 曲库扫描和文件直播放行 FLAC、WAV、MP3、APE，另有 CUE 分轨。FLAC 支持回放增益标签。曲间过渡仍是设置。 [E03](#e03) | 按需求补 AAC/M4A、ALAC 等解码和无缝衔接。原厂有 AAC、DSD 转 PCM 库，存在共享库不等于当前程序可直接链接。 |

### 无线

| 编号与功能 | 状态与建议优先级 | r140 证据与缺口 | 下一步与验收 |
|---|---|---|---|
| **F14　蓝牙发射与编码选择**<br>UART HCI、BlueZ、BlueALSA | 部分接通 · 优先 | 配对、重连、耳机播放、已协商编码显示与耳机音量已接。当前进程只启用 A2DP Source。CLI 支持选择编码，r140 未提供偏好与回退。 [E05](#e05) | 按双方能力提供自动、SBC、AAC、aptX、LDAC 等选项，显示实际生效值。验证耳机重连、抗干扰和码率策略。 |
| **F15　蓝牙接收与解码耳放**<br>BlueALSA A2DP Sink、bluealsa_profile | 未接通 · 下一步 | 原厂脚本可切换接收角色，设备自带 bluealsa-aplay。r140 仅解析发射端，无法接收手机音乐送本机 DAC。 [E05](#e05) | 做独立接收会话，接管本机输出，保证限音、拔出暂停和退出后恢复发射。 |
| **F16　耳机遥控与电量**<br>BlueZ、AVRCP、可选 Battery1 | 待验证 · 后续 | 板载蓝牙可用，未见 r140 对媒体会话、蓝牙动态按键和附件电量的完整接入。电量和遥控能力取决于对端。 [E05](#e05) | 用已配对耳机分别验证播放、切歌、音量和电量，防止系统与应用重复处理同一按键。 |
| **F17　Wi-Fi 连接管理**<br>cywdhd、wpa_supplicant、wpa_cli、DHCP | 部分接通 · 下一步 | 已实现 WLAN 开关、扫描、列表选网、密码、已保存网络连接与 IP。缺手动加入隐藏网络和完整的已知网络管理。 [E06](#e06) | 补隐藏 SSID、忘记网络、连接失败原因和休眠后重连。 |
| **F18　无线传歌、局域网媒体**<br>thttpd、cgic、shairport、dmrd、CIFS | 未接通 · 后续 | 原厂有 Wi-Fi 传歌页面、AirPlay、DLNA 工具与 CIFS 文件系统。自研界面无相应服务会话。网络电台、HiByLink 和 MQA 属于应用或协议层，不能靠加载驱动获得。 [E06](#e06) | 优先做用户主动开启的限时传歌，再评估播放接收和只读共享目录。需验证原厂服务与自研音频进程如何交接。 |

### 电源与时钟

| 编号与功能 | 状态与建议优先级 | r140 证据与缺口 | 下一步与验收 |
|---|---|---|---|
| **F19　整机待机与唤醒**<br>AXP2101、系统 PM、GPIO、Goodix、RTC | 部分接通 · 优先 | 屏幕和触摸已休眠，空闲关机、睡眠定时已有实现。内核提供 freeze、standby、mem，r140 未请求系统挂起。电池工作线程约 2 秒采样，插孔状态通常每 125 ms 检查。 [E07](#e07) | 先做无 USB、无传输、已暂停时的浅待机和 RTC 定时唤醒。逐测电源键、双击、插线、闹钟、重连和回退，最后评估 mem。 |
| **F20　充电上限保护**<br>MP2731、原厂 charge_protection | 未接通 · 优先 | 1.6 配置开启充电保护，原厂有达上限保持、低于阈值恢复、拔线释放逻辑。r140 有充电状态观测，无阈值控制。 [E08](#e08) | 先核对停充与保持系统供电是否独立、恢复条件和温度保护，再决定阈值。不能将 input_suspend 直接等同于只停充。 |
| **F21　USB DAC 充电策略**<br>MP2731、FUSB302B、USB 供电 | 仅有设置 · 下一步 | 说明书有充电及不充电模式，但 1.6 配置 `dac_charge_disable` 为 0。r140 的 USB 充电偏好未联动硬件。 [E08](#e08) | 结合 UAC 模式分别实测电脑与手机供电、切换和断线恢复。原厂配置与说明书差异须保留。 |
| **F22　供电协商与电池统计**<br>FUSB302B、MP2731、CW2015、AXP2101 | 部分接通 · 下一步 | 已读供电、温度、电量、电压、充电电流和间歇掉线。统计为电量和活动时长。当前 USB 对端未报告 PD。原厂标称 PD 2.0 最高 15 W。 [E08](#e08) | 补实际协商档位与异常原因。input_current_now 是限值，不能当实测功耗。电量计和 PMIC 此次分别为 100% 与 0%，剩余时间 8191 不宜展示。不据此宣称 PPS。 |
| **F23　硬件时钟、校时与唤醒**<br>rtc0、wakealarm、ntpd、ntpdate | 部分接通 · 下一步 | 已用 RTC 开机校时，应用调时保存 `clockOffset`。未见写回硬件时钟、网络校时或硬件唤醒调度。 [E07](#e07) | 统一系统 UTC 和显示时区，验证断电重启与挂起后定时器。RTC 可唤醒挂起不等于能关机开机。 |
| **F24　无线待机节电**<br>bt_suspend、bt_resume、rfkill、WLAN | 待验证 · 后续 | 有原厂蓝牙挂起恢复脚本和无线开关。r140 以蓝牙 Powered 和 Wi-Fi 脚本管理，未协调整机睡眠。 [E07](#e07) | 分开测空闲、蓝牙播放、Wi-Fi 传输，禁止播放或传输中关断无线。未见标准 cpufreq 接口。 |

### 显示与输入

| 编号与功能 | 状态与建议优先级 | r140 证据与缺口 | 下一步与验收 |
|---|---|---|---|
| **F25　界面图像搬运加速**<br>sa_hgl_dma、rmem_manager | 未接通 · 优先 | 原厂程序留有 HGL 映射和 DMA 写入调用线索，模块参数为 6 MiB。r140 直接画帧缓冲或 CPU 逐行复制。DMA 可候选用于矩形搬运，未证明加速缩放、模糊或绘制。 [E09](#e09) | 对照桌面拖动、列表与封面滑动，记录逐帧间隔、超过 18.18 ms 次数、最慢帧、触摸延迟、欠载和功耗。保留 CPU 回退。 |
| **F26　屏幕与触摸**<br>soc_fb、ST7701、PWM、gt9xx_touch | 已接通 · 维持 | 真机为 480×720 RGB565，虚拟高度 1440，两页同步翻转。支持亮度、触摸、休眠和硬件双击。模式名 62 不等于实测帧率。 [E09](#e09) | 以真实翻帧时间核验 55 fps 要求。320×480 是原型参考尺寸。 |
| **F27　实体键与耳机线控**<br>keyboard_gpio_add、keyboard_adc、sa_earpods_adc | 已接通 · 维持 | 四个输入节点均已打开。机身电源、上一曲、下一曲、播放和音量有事件处理。线控限定在 3.5 mm 在位且设置开启时。 [E10](#e10) | 用真实线控验证单击、多击和长按，避免把驱动就绪等同于已识别遥控器。 |
| **F28　LED 自动灯效**<br>SGM31324 | 部分接通 · 后续 | 已实现读回、充电呼吸、PCM 采样率变色和预览。DSD 与 MQA 颜色有预览，尚无真实格式事件触发。 [E10](#e10) | 先跟随真正的 DSD 播放状态。亮度和 write_pattern 节点存在，定制灯效需单独验证。 |

### 系统

| 编号与功能 | 状态与建议优先级 | r140 证据与缺口 | 下一步与验收 |
|---|---|---|---|
| **F29　死机自动恢复**<br>Ingenic WDT、/dev/watchdog | 未接通 · 下一步 | 看门狗设备和内核启停回调存在。r140 未打开。现有启动保护处理早退，无法覆盖进程还在但界面卡死。 [E11](#e11) | 先做外部心跳和故障记录，再验证硬件超时、升级豁免、防重启循环及 ADB 救援。此次未打开看门狗。 |
| **F30　系统更新与回退**<br>Recovery、双分区、UBI | 未接通 · 后续 | 原厂有恢复升级机制。当前是开发部署，设置中未接自研更新、校验及回退。 [E11](#e11) | 先做应用双版本与启动健康检查，保留 ADB。原厂刷包可能覆盖自研启动入口。 |
| **F31　配置与板级资源**<br>sa_config_module、sau、soc_efuse、GPIO、I²C | 底层复用 · 不单做 | 原厂私有配置设备、验证组件与芯片身份模块存在。底层总线和稳压器已为其他驱动提供服务。 [E12](#e12) | 不把这些节点当用户功能。未发现本机旋转传感器、计步、振动或独立录音 PCM 的可靠证据，不据通用固件字符串立项。 |

<a id="tests"></a>

## 复现与验收

### F01　原厂 OTG 插入脚本与两处识别逻辑不一致

原厂 `/etc/mdev.conf` 对分区事件调用 `/etc/mass_storage_inserting.sh`，脚本挂载到 `/tmp/mass_storage/$MDEV`。r140 的 `shell/apps/shelf.rs::drives` 和 `peripherals.rs::bus` 各维护一份前缀列表，两处都漏掉了原厂目录。

**离线复现**　提取这两处 Rust 判断，分别传入一行模拟的 `/proc/mounts` 记录。例如 `/dev/sda1 /tmp/mass_storage/sda1 exfat rw 0 0`。保持设备名和文件系统不变，替换第二列。下表是本轮实际运行的 6 个用例。

| 挂载点 | 文件管理识别 | USB 状态识别 | 修复后两处预期 |
|---|---|---|---|
| `/tmp/mass_storage/sda1` | 否 | 否 | 是 |
| `/usr/data/mnt/udisk_0` | 是 | 是 | 是 |
| `/mnt/usb` | 是 | 是 | 是 |
| `/media/usb` | 是 | 是 | 是 |
| `/run/media/disk` | 是 | 是 | 是 |
| `/` | 否 | 否 | 否 |

**修复边界**　共用一个解析器，同时校验块设备来源和真实挂载点。避免放宽到整个 `/tmp`。补测空格转义、多分区、同名目录、未挂载目录和播放中拔盘。当前证据证明解析遗漏，实盘挂载和播放仍需用 U 盘验收。

### F02–06　存储互斥和调试恢复

- 本次 TF 卡 `mmcblk0p1` 以只读方式挂载。此前读取 `.lma/meta` 出现 FAT 错误。单凭 `ro` 无法区分主动保护和文件系统异常，不应把该目录名写成跳过规则。
- 文件传输先用备用卡做只读导出。停止扫描和本地读写，确认卸载成功后交给主机。导出期间本机不得同时挂载写入。弹出后再挂载、校验、刷新曲库。
- 原厂脚本会操作 configfs。当前 USB 设备态只绑定 `ffs.adb`。先验证切换超时与自动恢复，再测试复合设备。切到 OTG 主机角色时，同一物理口无法维持 USB 设备态 ADB。
- 分开记录 UAC2 输入、OTG 音频输出、存储导出三组结果。每组测试正常拔线、切换失败、应用重启和回到设备态后 ADB 可用性。

### F07–12　输出路由和静音保护

| ALSA 控件 | r140 行为及原厂证据 |
|---|---|
| Left Playback Volume、Right Playback Volume | 成对设置，核对双 DAC。耳机增益与线路输出使用不同电平。 |
| Output Port Switch | 3.5 mm PO、LO 对应 2、1，4.4 mm PO、LO 对应 3、7。双插优先口可选，不代表两个口同时输出。 |
| NOS_EN、Digital Filter | 已接入。NOS 开启时暂停滤波选择。核验实际双芯片状态，不能单看混音器返回值。 |
| DOP_EN | 初始写 0。驱动保存模式，仍依赖正确的 DSD 数据和声卡参数。 |
| DRE_EN | 初始写 0。存在寄存器写入路径，听感和指标未验证。 |
| Mute Output、Soft Mute | 此版驱动两个写入回调均直接返回 0，不可用作静音保障。 |

音频验收先在空载或合适测试负载下验证静音、电平和故障回退。LO 只接外部放大器或测量设备。分别记录读回、接收机锁定、实际出声与电气测量，不能把其中一项当作另三项的证明。高采样率 PCM、DSD、蓝牙和数字输出需分别验证。

### F19–24　分开验证面板休眠、整机待机与充电

- **r140 已验证**　屏幕熄灭时，开启双击走 Goodix 手势模式，关闭时释放触摸中断并关闭 ALDO2。原机通过 `gesture_sw` 配合 `FBIOBLANK`。用户确认单击不亮、双击亮屏，内核有硬件双击记录。
- **此前功耗对照**　满电、连接 USB、音乐暂停、充电电流读数为零。6 对交替窗口，每段 26 次剔除最初 8 次，保留 216 次。关闭平均 775.2 mW，开启 785.5 mW，配对均差 +10.3 mW，近似 95% 区间 −36.3 至 +56.9 mW。测量对象为整机 USB 输入，不能据此推算电池续航损失或深度待机收益。
- **整机待机未验证**　先测暂停、无 USB 和无传输时的浅待机。逐项测试 RTC、电源键、触摸、插线唤醒及超时恢复。播放、传歌、升级或 USB DAC 工作期间不得误入深度待机。记录唤醒时延、失败次数和音频恢复状态。
- **充电保护未验证**　原厂 `charge_protection=1`，存在保持、恢复和移除线缆分支。原厂说明书列出 USB DAC 不充电模式，但 1.6 的 `dac_charge_disable=0`。需分别验证充电电流、系统供电与 USB 枚举，不能混用两类开关。

### F25–26　DMA 对照实验

**后续实测**　[HGL DMA 与显示刷新实测](hgl-r140.md) 已在独立探针确认矩形复制能力和耗时。r140 正式程序保留 CPU 直绘。以下为接入前核查与整机测试要求。

真机为 480 × 720、RGB565、每行 960 字节，虚拟高度 1440。驱动报告 `U:480x720p-62`，两页同步翻转。原厂程序有 HGL 映射和 DMA 错误处理线索，模块参数为 6 MiB。尚未证明实际调用频率、收益或支持缩放和模糊。

保持音乐、采样率、音效、亮度、手势轨迹和缓存状态一致。分别测试桌面拖动、侧滑返回、列表滚动、控制中心和封面切换。只统计持续运动区间，同时记录触摸到首帧时延、实际显示帧间隔、最慢帧、超过 1000/55 ms 的次数、音频欠载和功耗。**不能用平均帧率替代逐帧检查。** 如出现超限，保留对应时间点和原始记录，检查 CPU 合成、内存搬运和同步等待各自耗时。

<a id="modules"></a>

## 32 个已加载模块

以 `/module_driver/*.ko` 的文件名去扩展名，和 `/proc/modules` 第一列比对，集合一致。USB Audio、RTC、看门狗等内核内置驱动不计入此表。

| 模块 | 作用 | 应用关系 |
|---|---|---|
| `x1600_hiby_r3proii_sound_card` | 声卡与输出选择 | 模拟端口已接。DoP 与同轴路径尚未用。 |
| `codec_cs43198_dual` | 双 DAC | 左右声道、滤波、NOS 已接。DRE 待验证，两个静音控件为空回调。 |
| `sa_sound_hbc3000` | 音频时钟与数字路由 | 本机 PCM 由声卡间接使用。支持采样率、时钟电源与 S/PDIF 分支。 |
| `soc_aic` | I²S 音频控制器 | 由 ALSA PCM 使用。和界面图像 DMA 分属不同用途。 |
| `sa_sound_switch` | 耳机插入检测 | 3.5 mm 用 ADC，4.4 mm 用 GPIO。线路模式由软件选择。 |
| `sa_earpods_adc` | 有线耳机按键 | event3 已打开。依赖 3.5 mm 插入检测。 |
| `soc_adc` | 模拟采样 | 为机身按键、耳机线控及插孔检测服务。 |
| `keyboard_adc` | 机身电阻按键 | event2 负责播放、音量与下一曲。 |
| `keyboard_gpio_add` | 机身 GPIO 按键 | event0 负责电源和上一曲，原厂两键均标记可唤醒。 |
| `gt9xx_touch` | Goodix 触摸 | event1，正常触控及熄屏手势已接。 |
| `soc_fb` | 显示帧缓冲 | 双缓冲、同步翻页、面板休眠已接。 |
| `lcd_st7701_sbtc033001` | 液晶面板 | 随显示驱动上电、初始化、熄屏和恢复。 |
| `pwm_backlight` | 背光 | 应用调节亮度。驱动报告上限为 101。 |
| `soc_pwm` | PWM | 间接服务背光，未发现需要独立开放的用户入口。 |
| `sa_hgl_dma` | HGL 图像搬运 | 原厂使用，r140 未调用。需实测调用成本。 |
| `rmem_manager` | 保留内存 | 供帧缓冲和 HGL 使用，不能将 6 MiB 参数解读为额外可用内存。 |
| `leds_sgm31324_add` | 指示灯 | 预置灯效已接，具体播放事件覆盖不完整。 |
| `cywdhd` | Wi-Fi 无线网卡 | 已有 WLAN 连接管理。蓝牙另走串口 HCI 和 BlueZ。 |
| `soc_msc` | MMC 与 SDIO | TF 卡与无线网卡基础。U 盘依赖 USB 存储驱动。 |
| `fusb302b_add` | USB-C 接口与 PD | 板级注册 FUSB302，内核负责协商，应用目前观察角色。 |
| `mp2731` | 充电管理 | 充电信息已读，上限保护和 DAC 供电偏好未联动。 |
| `cw2015` | 电量计 | 应用采用 battery 的电量和电压，剩余时长读数需验证。 |
| `axp2101` | 电源管理 | 由内核管理稳压器与休眠供电。无需 UI 直接写供电轨。 |
| `gpio_aw95016_add` | GPIO 扩展 | 已绑定 pca953x，为板级扩展信号服务。 |
| `soc_gpio` | 片上 GPIO | 板级线路基础设施，避免与内核争用。 |
| `soc_i2c` | 硬件 I²C | 驱动及 DAC 回读依赖的总线基础设施。 |
| `i2c_gpio_add` | GPIO 模拟 I²C | 为板级设备提供总线，不需作为独立功能。 |
| `sa_config_module` | 厂商私有配置 | 有 /dev/sa-config 和 ioctl，具体字段契约待确认。 |
| `sau` | 厂商验证 | 有验证相关符号，不属于播放器音效或可选硬件能力。 |
| `soc_efuse` | 片上身份与熔丝 | 可用于板级识别。本次未读取芯片标识或写入。 |
| `soc_utils` | 平台支持 | 时钟等平台公共服务，供其他模块调用。 |
| `utils` | 驱动公共依赖 | 模块共用的底层函数，无需新增用户选项。 |

<a id="evidence"></a>

## 证据与源码定位

本地归档位于 `r3rust/out/r140-driver-audit/`，其中 `index.html` 可筛选，`path-test.rs` 为离线复现。下文源码相对 r140 快照的 `player/src/`，现已归档至 `r3rust/out/r140/player-source.tar.gz`。这些构建目录由 Git 忽略，全新检出可能没有原始文件。下表保留核查要点、原始记录名和源码位置，便于重新采集或定位同名实现。

| 证据 | 核查内容 | 对应源码 | 本地记录 |
|---|---|---|---|
| <a id="e01"></a>**E01　存储与路径复现** | 原厂 /etc/mdev.conf 和 mass_storage_inserting.sh。取 r140 的 drives 函数和 bus 挂载判断编译，输入 6 条模拟挂载记录。/tmp/mass_storage/sda1 两处均为 false，未实插 U 盘。 | `shell/apps/shelf.rs`<br>`peripherals.rs`<br>`main.rs`<br>`shell/card_guard.rs` | `automount.txt`<br>`details.txt`<br>`live.txt`<br>`path-test.rs`<br>`path-test.txt` |
| <a id="e02"></a>**E02　USB 与角色** | 核对 configfs、内核功能符号、/sys/bus/usb/drivers、原厂 uac_device_config.sh 和 usb_dev_mass_storage.sh。未运行切换脚本。 | `peripherals.rs`<br>`shell/board.rs`<br>`shell/apps/settings/catalog.rs`<br>`audio.rs` | `interfaces.txt`<br>`more.txt`<br>`device.txt`<br>`verify.txt`<br>`stock.txt` |
| <a id="e03"></a>**E03　音频与数字路由** | 原厂 ot_devices.json、HBC3000 及声卡符号。比对原厂接口和应用实际打开的输出端。未连接外置 DAC 或同轴接收机。 | `audio.rs`<br>`dac.rs`<br>`eq.rs`<br>`card_scan.rs`<br>`shell/apps/settings/catalog.rs` | `conf.txt`<br>`chips.txt`<br>`verify.txt` |
| <a id="e04"></a>**E04　混音器和插孔** | 核对实际 9 个混音控件。原厂驱动中 cs43198_mute_put 和 cs43198_soft_mute_put 只返回 0，cs43198_dre_en_put 转调寄存器写入函数。校验驱动哈希见下。 反汇编归档位于 `r3rust/out/r119/stock/`，两份模块哈希与本次真机一致。 | `dac.rs`<br>`audio.rs`<br>`shell/preferences.rs` | `integrity.txt`<br>`device.txt`<br>`chips.txt` |
| <a id="e05"></a>**E05　蓝牙** | 设备的 bluealsa --help、bluealsa-cli --help、bluealsa_profile 与当前进程。发射和接收帮助列出 SBC、AAC、aptX、aptX-HD、LDAC、UAT，发射另有 UAT_TWS。编译支持不保证特定耳机可用。 | `bluetooth.rs`<br>`audio/wireless.rs` | `chips.txt`<br>`more.txt`<br>`extra.txt` |
| <a id="e06"></a>**E06　网络服务** | 核对原厂 Wi-Fi 脚本、服务文件和网络前端。服务存在未验证自研系统互通，也未启动监听。 | `main.rs`<br>`shell/apps/settings/mod.rs` | `automount.txt`<br>`more.txt`<br>`conf.txt` |
| <a id="e07"></a>**E07　待机与时钟** | 核对 /sys/power/state、RTC、Goodix 和 GPIO 的 wakeup。当前仅验证接口。未写入待机模式，未修改时钟。 | `panel_power.rs`<br>`main.rs`<br>`shell/timepiece.rs`<br>`shell/apps/clock.rs` | `verify.txt`<br>`extra.txt`<br>`automount.txt`<br>`misc.txt` |
| <a id="e08"></a>**E08　充电与电量** | 原厂 set_functions.json、原厂程序保护相关日志字符串与 power_supply。标志位和文件权限不等于当前板级可用效果，未改寄存器。 | `peripherals.rs`<br>`shell/board.rs`<br>`shell/energy.rs`<br>`shell/apps/settings/catalog.rs` | `flags.txt`<br>`device.txt`<br>`interfaces.txt`<br>`drv.txt` |
| <a id="e09"></a>**E09　显示与 DMA** | 核对 480×720 模式、960 字节行跨度、2 帧缓冲、同步翻页参数、映射与 DMA 符号。原厂程序含 hgl_fb 的 DMA 写入和映射错误字符串，未跟踪实际调用次数。 | `main.rs`<br>`panel_power.rs`<br>`canvas.rs` | `live.txt`<br>`verify.txt`<br>`more.txt`<br>`chips.txt` |
| <a id="e10"></a>**E10　输入与灯效** | 核对 /proc/bus/input/devices、播放器打开的输入文件、按键配置及 LED 设备。 | `main.rs`<br>`shell/board.rs`<br>`peripherals.rs` | `device.txt`<br>`chips.txt`<br>`automount.txt` |
| <a id="e11"></a>**E11　恢复机制** | Ingenic 看门狗与原厂 upgrade 配置可见。开发启动入口见 [启动脚本](../../r3dev/overlay/usr/bin/hiby_player.sh)。未测试超时或执行恢复升级。 | `main.rs`<br>`shell/apps/settings/catalog.rs` | `misc.txt`<br>`interfaces.txt`<br>`flags.txt` |
| <a id="e12"></a>**E12　模块与内置设备** | 比对 /module_driver/*.ko 和 /proc/modules。内核内置驱动及用户态工具另列，不计入 32。未读写私有配置和熔丝。 | `main.rs` | `integrity.txt`<br>`device.txt`<br>`interfaces.txt`<br>`oem.txt` |

### 版本指纹

| 文件 | SHA-256 |
|---|---|
| 运行中的 `r3player` | `db8020c7d988be0048560f5634cfa1b27157c0a092a90c178039c095e97c814f` |
| `/usr/bin/hiby_player` | `a28f4f11006e8f87a55fb9213180208c2420a016e534e7a9cc0cc556908241b7` |
| `/usr/resource/ot_devices.json` | `2b41419a9ba39ecf75f55e1d21980f9d4f18278f2ccc93143ab4ee934c39af39` |
| `/module_driver/codec_cs43198_dual.ko` | `35c6e0827208de0d04f35988f07bd9d8c4f8261132240b1fdc2f49c25e2f8330` |
| `/module_driver/x1600_hiby_r3proii_sound_card.ko` | `ef61b2354f793c14df412597b986cd2989273bea53fb7c08f2751a799e8eb1d2` |

整机规格、USB 工作模式、蓝牙和 DSD 输出规则参考[海贝 R3 Pro II 官方说明书](https://guide.hiby.com/docs/products/audio_player/hiby_r3proii/guide/)。芯片规格参考 [Cirrus Logic CS43198](https://www.cirrus.com/products/cs43198)。判断当前播放器是否接通，以对应版本的代码、回读和实测为准。
