/**
 * review/reference.ts
 * 由 legacy/index.html 拆分：原行 12439-12752
 */

// Review tools stay outside the device hit-test plane. The r140 table is an
// embedded, offline snapshot, with the same 31 IDs as the acceptance record.
export const reference7=[
  {
    "id": "F01",
    "title": "OTG U 盘识别",
    "scope": "usb-storage、mdev",
    "status": "部分接通",
    "priority": "优先",
    "detail": "文件管理可浏览已识别挂载点并播放单个文件。原厂插入脚本使用 /tmp/mass_storage/$MDEV，文件管理和 USB 状态页均漏掉此路径。当前只保留一个 USB 挂载点。",
    "target": "统一解析挂载表，按设备号和真实挂载点验证，支持多分区与安全弹出。验证播放中拔盘。",
    "page": "usbStatus"
  },
  {
    "id": "F02",
    "title": "TF 卡保护与热插拔",
    "scope": "soc_msc、vfat、exfat",
    "status": "部分接通",
    "priority": "优先",
    "detail": "已有自动挂载、扫描、按卡只读保护及异常目录防护。本次 mmcblk0p1 以 ro 挂载。尚缺面向用户的只读原因、文件系统错误及导出前检查。",
    "target": "区分主动保护和内核只读，故障卡默认禁止写入导出。测试时用备用卡。",
    "page": "storageInfo"
  },
  {
    "id": "F03",
    "title": "USB 角色选择",
    "scope": "FUSB302B、Type-C、OTG 控制器",
    "status": "仅有设置",
    "priority": "优先",
    "detail": "可读取主机、设备、连接功能和电压。设置里自动、设备、OTG 只保存偏好。当前是 device、sink，UDC 为 high-speed。",
    "target": "建立统一 USB 状态管理，含拔线、切换失败、超时回退和 ADB 恢复。主机态不能指望同一口继续 USB ADB。",
    "page": "usb"
  },
  {
    "id": "F04",
    "title": "连接电脑传歌",
    "scope": "mass_storage、configfs、UDC",
    "status": "仅有设置",
    "priority": "优先",
    "detail": "原厂有导出脚本，当前只绑定 ffs.adb。菜单选择文件传输不会把 TF 卡交给电脑。",
    "target": "先只读导出备用卡。确认本地无打开文件且卸载成功后再独占导出，安全弹出后重挂和增量扫描。验证复合 ADB。",
    "page": "usb"
  },
  {
    "id": "F05",
    "title": "USB DAC 输入与反馈",
    "scope": "uac_sa、HID、dynamic_feedback",
    "status": "仅有设置",
    "priority": "优先",
    "detail": "可把播放器做成电脑或手机的 USB 声卡。内核有 UAC 功能及反馈属性，原厂脚本含音频和 HID。r140 没有枚举、收流、送 DAC 或反馈切换。",
    "target": "先跑通 UAC2 双声道 PCM、切采样率与拔线静音，再测反馈、媒体键和 ADB 并存。不要直接运行会拆卸 configfs 的原厂脚本。",
    "page": "usb"
  },
  {
    "id": "F06",
    "title": "外接 USB 解码器",
    "scope": "snd-usb-audio、Type-C Host",
    "status": "未接通",
    "priority": "下一步",
    "detail": "原厂可把数字音频送到小尾巴。r140 的正式输出是本机或蓝牙，未按外设枚举、协商 PCM 和处理断连。",
    "target": "动态选择外部声卡，先验证 PCM、数字限音和断开暂停，再测 DoP 与 Native。不能硬编码原厂卡号。",
    "page": "usb"
  },
  {
    "id": "F07",
    "title": "本机 DSD 与 DoP",
    "scope": "双 CS43198、HBC3000、板级声卡、soc_aic",
    "status": "仅有设置",
    "priority": "优先",
    "detail": "板级存在 DOP_EN 和 DSD 回调。原厂模拟输出的三种 DSD 策略均映射 dop。r140 启动将 DOP_EN 置零，DSD 页面仅演示，未扫描 DSF、DFF。",
    "target": "先实现 DSF 解析和 DSD64，验证实际位流、双 DAC 状态、跳转与切回 PCM。逐级验证 DSD128/256，分清直通和转 PCM。",
    "page": "dsd"
  },
  {
    "id": "F08",
    "title": "同轴数字输出",
    "scope": "S/PDIF、HBC3000、Output Port Switch",
    "status": "仅有设置",
    "priority": "下一步",
    "detail": "原厂端口配置及声卡切换分支均存在。r140 只允许模拟端口 1、2、3、7。设备只看到 pcmC0D0p，不能按配置假定存在第二个 PCM 节点。",
    "target": "先用外接接收机确认 44.1/48/96/192 kHz 锁定和切换。原厂同轴 DSD64 走 DoP，更高档转 PCM。",
    "page": "dsd"
  },
  {
    "id": "F09",
    "title": "DAC 的 DRE_EN",
    "scope": "codec_cs43198_dual",
    "status": "待验证",
    "priority": "下一步",
    "detail": "反汇编确认有实际写寄存器的路径。r140 首次初始化写 0，未做用户可选和双芯片状态验证。不能据此判断听感或保证提升。",
    "target": "查清与滤波、NOS、音量的关系，再测双芯片回读、底噪和失真。保留现有默认值。",
    "page": "dacRead"
  },
  {
    "id": "F10",
    "title": "Mute Output 与 Soft Mute",
    "scope": "codec_cs43198_dual",
    "status": "无有效接口",
    "priority": "不单做",
    "detail": "两个混音器写回调都直接返回，DAI 数字静音回调也相同。控件存在不代表硬件静音生效。",
    "target": "沿用软件淡入淡出、双 DAC 衰减和路由保护。不要将这两项做成用户开关或安全兜底。",
    "page": "dacRead"
  },
  {
    "id": "F11",
    "title": "模拟音频与插孔切换",
    "scope": "sa_sound_switch、soc_adc、双 DAC、板级声卡",
    "status": "已接通",
    "priority": "维持",
    "detail": "3.5 和 4.4 的 PO、LO 都有路由。双插默认 4.4，可改优先口。支持拔出暂停、LO 固定电平、增益与左右 DAC 检查。LO 由软件确认，非独立插孔检测。",
    "target": "补上分插口的音量记忆和警告策略评审。原厂索引不能直接套到本机软件增益。线路实际电压仍需仪器验证。",
    "page": "dac"
  },
  {
    "id": "F12",
    "title": "PCM、NOS、数字滤波",
    "scope": "soc_aic、HBC3000、codec_cs43198_dual",
    "status": "已接通",
    "priority": "维持",
    "detail": "已接本机 16/24 位 PCM、四档滤波及 NOS，读取双芯片状态。原厂标称 PCM 384 kHz，图示 EQ 的软件边界为 192 kHz。",
    "target": "另验 352.8/384 kHz 实际协商值、连续播放和欠载。配置中更高数字不能直接当规格。",
    "page": "graphic"
  },
  {
    "id": "F13",
    "title": "本地格式与播放处理",
    "scope": "用户态解码、ALSA",
    "status": "部分接通",
    "priority": "下一步",
    "detail": "曲库扫描和文件直播放行 FLAC、WAV、MP3、APE，另有 CUE 分轨。FLAC 支持回放增益标签。曲间过渡仍是设置。",
    "target": "按需求补 AAC/M4A、ALAC 等解码和无缝衔接。原厂有 AAC、DSD 转 PCM 库，存在共享库不等于当前程序可直接链接。",
    "page": "playFlow"
  },
  {
    "id": "F14",
    "title": "蓝牙发射与编码选择",
    "scope": "UART HCI、BlueZ、BlueALSA",
    "status": "部分接通",
    "priority": "优先",
    "detail": "配对、重连、耳机播放、已协商编码显示与耳机音量已接。当前进程只启用 A2DP Source。CLI 支持选择编码，r140 未提供偏好与回退。",
    "target": "按双方能力提供自动、SBC、AAC、aptX、LDAC 等选项，显示实际生效值。验证耳机重连、抗干扰和码率策略。",
    "page": "bt"
  },
  {
    "id": "F15",
    "title": "蓝牙接收与解码耳放",
    "scope": "BlueALSA A2DP Sink、bluealsa_profile",
    "status": "未接通",
    "priority": "下一步",
    "detail": "原厂脚本可切换接收角色，设备自带 bluealsa-aplay。r140 仅解析发射端，无法接收手机音乐送本机 DAC。",
    "target": "做独立接收会话，接管本机输出，保证限音、拔出暂停和退出后恢复发射。",
    "page": "bt"
  },
  {
    "id": "F16",
    "title": "耳机遥控与电量",
    "scope": "BlueZ、AVRCP、可选 Battery1",
    "status": "待验证",
    "priority": "后续",
    "detail": "板载蓝牙可用，未见 r140 对媒体会话、蓝牙动态按键和附件电量的完整接入。电量和遥控能力取决于对端。",
    "target": "用已配对耳机分别验证播放、切歌、音量和电量，防止系统与应用重复处理同一按键。",
    "page": "bt"
  },
  {
    "id": "F17",
    "title": "Wi-Fi 连接管理",
    "scope": "cywdhd、wpa_supplicant、wpa_cli、DHCP",
    "status": "部分接通",
    "priority": "下一步",
    "detail": "已实现 WLAN 开关、扫描、列表选网、密码、已保存网络连接与 IP。缺手动加入隐藏网络和完整的已知网络管理。",
    "target": "补隐藏 SSID、忘记网络、连接失败原因和休眠后重连。",
    "page": "wifiPlus"
  },
  {
    "id": "F18",
    "title": "无线传歌、局域网媒体",
    "scope": "thttpd、cgic、shairport、dmrd、CIFS",
    "status": "未接通",
    "priority": "后续",
    "detail": "原厂有 Wi-Fi 传歌页面、AirPlay、DLNA 工具与 CIFS 文件系统。自研界面无相应服务会话。网络电台、HiByLink 和 MQA 属于应用或协议层，不能靠加载驱动获得。",
    "target": "优先做用户主动开启的限时传歌，再评估播放接收和只读共享目录。需验证原厂服务与自研音频进程如何交接。",
    "page": "wirelessShare"
  },
  {
    "id": "F19",
    "title": "整机待机与唤醒",
    "scope": "AXP2101、系统 PM、GPIO、Goodix、RTC",
    "status": "部分接通",
    "priority": "优先",
    "detail": "屏幕和触摸已休眠，空闲关机、睡眠定时已有实现。内核提供 freeze、standby、mem，r140 未请求系统挂起。电池工作线程约 2 秒采样，插孔状态通常每 125 ms 检查。",
    "target": "先做无 USB、无传输、已暂停时的浅待机和 RTC 定时唤醒。逐测电源键、双击、插线、闹钟、重连和回退，最后评估 mem。",
    "page": "sleepInfo"
  },
  {
    "id": "F20",
    "title": "充电上限保护",
    "scope": "MP2731、原厂 charge_protection",
    "status": "未接通",
    "priority": "优先",
    "detail": "1.6 配置开启充电保护，原厂有达上限保持、低于阈值恢复、拔线释放逻辑。r140 有充电状态观测，无阈值控制。",
    "target": "先核对停充与保持系统供电是否独立、恢复条件和温度保护，再决定阈值。不能将 input_suspend 直接等同于只停充。",
    "page": "powerInfo"
  },
  {
    "id": "F21",
    "title": "USB DAC 充电策略",
    "scope": "MP2731、FUSB302B、USB 供电",
    "status": "仅有设置",
    "priority": "下一步",
    "detail": "说明书有充电及不充电模式，但 1.6 配置 dac_charge_disable 为 0。r140 的 USB 充电偏好未联动硬件。",
    "target": "结合 UAC 模式分别实测电脑与手机供电、切换和断线恢复。原厂配置与说明书差异须保留。",
    "page": "usb"
  },
  {
    "id": "F22",
    "title": "供电协商与电池统计",
    "scope": "FUSB302B、MP2731、CW2015、AXP2101",
    "status": "部分接通",
    "priority": "下一步",
    "detail": "已读供电、温度、电量、电压、充电电流和间歇掉线。统计为电量和活动时长。当前 USB 对端未报告 PD。原厂标称 PD 2.0 最高 15 W。",
    "target": "补实际协商档位与异常原因。input_current_now 是限值，不能当实测功耗。电量计和 PMIC 此次分别为 100% 与 0%，剩余时间 8191 不宜展示。不据此宣称 PPS。",
    "page": "powerInfo"
  },
  {
    "id": "F23",
    "title": "硬件时钟、校时与唤醒",
    "scope": "rtc0、wakealarm、ntpd、ntpdate",
    "status": "部分接通",
    "priority": "下一步",
    "detail": "已用 RTC 开机校时，应用调时保存 clockOffset。未见写回硬件时钟、网络校时或硬件唤醒调度。",
    "target": "统一系统 UTC 和显示时区，验证断电重启与挂起后定时器。RTC 可唤醒挂起不等于能关机开机。",
    "page": "clockZones"
  },
  {
    "id": "F24",
    "title": "无线待机节电",
    "scope": "bt_suspend、bt_resume、rfkill、WLAN",
    "status": "待验证",
    "priority": "后续",
    "detail": "有原厂蓝牙挂起恢复脚本和无线开关。r140 以蓝牙 Powered 和 Wi-Fi 脚本管理，未协调整机睡眠。",
    "target": "分开测空闲、蓝牙播放、Wi-Fi 传输，禁止播放或传输中关断无线。未见标准 cpufreq 接口。",
    "page": "sleepInfo"
  },
  {
    "id": "F25",
    "title": "界面图像搬运加速",
    "scope": "sa_hgl_dma、rmem_manager",
    "status": "未接通",
    "priority": "优先",
    "detail": "原厂程序留有 HGL 映射和 DMA 写入调用线索，模块参数为 6 MiB。r140 直接画帧缓冲或 CPU 逐行复制。DMA 可候选用于矩形搬运，未证明加速缩放、模糊或绘制。",
    "target": "对照桌面拖动、列表与封面滑动，记录逐帧间隔、超过 18.18 ms 次数、最慢帧、触摸延迟、欠载和功耗。保留 CPU 回退。",
    "page": "screenInfo"
  },
  {
    "id": "F26",
    "title": "屏幕与触摸",
    "scope": "soc_fb、ST7701、PWM、gt9xx_touch",
    "status": "已接通",
    "priority": "维持",
    "detail": "r140 实测分辨率为 480×720，虚拟高度 1440，两页同步翻转。支持亮度、触摸、休眠和硬件双击。模式名 62 不等于实测帧率。",
    "target": "以真实翻帧时间核验 55 fps 要求。320×480 是原型参考尺寸。",
    "page": "screenInfo"
  },
  {
    "id": "F27",
    "title": "实体键与耳机线控",
    "scope": "keyboard_gpio_add、keyboard_adc、sa_earpods_adc",
    "status": "已接通",
    "priority": "维持",
    "detail": "四个输入节点均已打开。机身电源、上一曲、下一曲、播放和音量有事件处理。线控限定在 3.5 mm 在位且设置开启时。",
    "target": "用真实线控验证单击、多击和长按，避免把驱动就绪等同于已识别遥控器。",
    "page": "controls"
  },
  {
    "id": "F28",
    "title": "LED 自动灯效",
    "scope": "SGM31324",
    "status": "部分接通",
    "priority": "后续",
    "detail": "已实现读回、充电呼吸、PCM 采样率变色和预览。DSD 与 MQA 颜色有预览，尚无真实格式事件触发。",
    "target": "先跟随真正的 DSD 播放状态。亮度和 write_pattern 节点存在，定制灯效需单独验证。",
    "page": "led"
  },
  {
    "id": "F29",
    "title": "死机自动恢复",
    "scope": "Ingenic WDT、/dev/watchdog",
    "status": "未接通",
    "priority": "下一步",
    "detail": "看门狗设备和内核启停回调存在。r140 未打开。现有启动保护处理早退，无法覆盖进程还在但界面卡死。",
    "target": "先做外部心跳和故障记录，再验证硬件超时、升级豁免、防重启循环及 ADB 救援。此次未打开看门狗。",
    "page": "boardHealth"
  },
  {
    "id": "F30",
    "title": "系统更新与回退",
    "scope": "Recovery、双分区、UBI",
    "status": "未接通",
    "priority": "后续",
    "detail": "原厂有恢复升级机制。当前是开发部署，设置中未接自研更新、校验及回退。",
    "target": "先做应用双版本与启动健康检查，保留 ADB。原厂刷包可能覆盖自研启动入口。",
    "page": "boardHealth"
  },
  {
    "id": "F31",
    "title": "配置与板级资源",
    "scope": "sa_config_module、sau、soc_efuse、GPIO、I²C",
    "status": "底层复用",
    "priority": "不单做",
    "detail": "原厂私有配置设备、验证组件与芯片身份模块存在。底层总线和稳压器已为其他驱动提供服务。",
    "target": "不把这些节点当用户功能。未发现本机旋转传感器、计步、振动或独立录音 PCM 的可靠证据，不据通用固件字符串立项。",
    "page": "deviceInfo"
  }
];
