# R3PRO2 播放器全量测试与性能优化 - 实施计划

> 执行约定：一次只推进一个 ready 项；每个用例记录“版本 / 前置数据 / 步骤 / 预期 / 实际 / 证据路径”。失败先保留日志与截图，不允许只写“通过”。设备操作遵守 spec.md 的非破坏性边界。测试产物统一放在 `r3rust/out/qa-20261211/`，临时脚本放在 `r3rust/tmp/qa/`。

## Task QA-01: 冻结基线、备份与测试隔离
- **Status**: `completed`
- **Priority**: high
- **Depends On**: None
- **Description**:
  - 记录当前 commit、工作区 diff、源码文件哈希、设备 r3player MD5、构建时间和系统版本。
  - 留存优化前二进制 `r3rust/out/qa-20261211/baseline/r3player`、当前源码 patch、设备配置备份（state/library/eq/home/ui 及相关无线状态）。
  - 建立结果目录、用例矩阵、原始日志与截图目录；确认测试样本与用户数据隔离方案，不修改真实曲库。
  - 确认交叉编译、adb、UI 脚本、帧转储、内存采集和重启链路可用。
- **Acceptance Criteria Addressed**: AC-4, AC-6, AC-9
- **Test Requirements**:
  - `rule` TR-01.1: 本地与设备二进制 MD5 一致，baseline 文件可读取，源码 patch 可用于还原；证据为 `baseline/manifest.txt`、MD5 输出和 `git diff` patch。
  - `rule` TR-01.2: 所有待保护配置均已备份并有 SHA256/大小记录；真实曲库文件未被改动；证据为 `baseline/device-config/` 与清单。
  - `rule` TR-01.3: 空目录启动、R3_SCRIPT、日志拉取、截图转换和内存采样各完成一次冒烟；证据为对应日志和一张 PNG。
- **Execution Notes**:
  - 2026-12-11 首次夹具冒烟失败：PowerShell 写出的 `/tmp/qa.env` 为 CRLF，设备 sh 将路径截断并报 `qa-r3: not found`，导致 Rust 播放器未启动、屏幕停留在原厂 UI。`qa-r3player-baseline` 与正式二进制 MD5 完全相同，并非旧版程序。
  - 已用 `/usr/data/r3dev/run.sh` 恢复正式启动；PID 20833 的 `/proc/<pid>/exe` 指向 `/usr/data/r3dev/r3player`，MD5 `32f9d9884494b7c1e437ae3f3267c35a`。临时 `/tmp/qa.env` 已删除。
  - 后续所有推送到设备的 sh/env 必须强制 LF，并先做 `sh -n` 语法检查；未通过前不得执行。真机自动化暂停，先完成宿主侧工作。
- **Completion Evidence**:
  - TR-01.1 通过：本机与设备二进制 MD5 均为 `32f9d9884494b7c1e437ae3f3267c35a`；`baseline/worktree.patch`（22474 B）可还原未提交改动；`baseline/source-sha256.csv` 覆盖全部源码文件。
  - TR-01.2 通过：`state.txt`/`library.txt`/`eq.conf`/`home.conf`/`ui.conf` 已备份到 `baseline/device-config/` 并记录 SHA256，设备侧另存 `/usr/data/r3dev/qa-original/`；真实曲库未写入（清点 6216 文件 / 5015 曲目，只读挂载 `ro`）。
  - TR-01.3 通过：`runs/smoke03/` 完成一次基线启动——`player.log` 含 `font at 724ms`、`first flip ok=true at 3005ms`、UI 脚本点击生效（`route=Library`），`memory.csv` 34 行，`frame.png` 为音乐库页面。
  - 清单与事故记录见 `r3rust/out/qa-20261211/baseline/manifest.txt`。

## Task QA-02: 建立用例矩阵与自动化采集工具
- **Status**: `completed`
- **Priority**: high
- **Depends On**: QA-01
- **Description**:
  - 按源码 Route/App/Action/持久化字段和 PRD 已完成项展开用例，分配 ID、优先级、前置条件和证据要求。
  - 扩展现有 R3_SCRIPT 批跑能力或编写设备端编排脚本，支持固定等待、截图触发、日志分段、状态文件快照和 `/proc` 指标采样。
  - 增加必要的测试专用可观测性（如帧计数、缓存/队列规模），只能在既有 `R3_PROF`/`R3_TRACE` 等开关下输出，默认关闭且不逐帧写持久存储。
  - 建立日志解析与指标汇总脚本，输出每轮 draw/flip/select、RSS、MemAvailable、启动时间和错误事件。
- **Acceptance Criteria Addressed**: AC-1, AC-4, AC-8
- **Test Requirements**:
  - `rule` TR-02.1: 用例矩阵覆盖全部 Route、App、Action、后台任务和持久化字段，每项有唯一 ID、优先级和证据要求；无“待测但未定义步骤”的条目。
  - `rule` TR-02.2: 同一 UI 脚本连续运行两次可得到可比较的时间序列和截图，日志含运行 ID/版本；证据为两轮原始产物。
  - `rubric` TR-02.3: 采集工具对正常时序的干扰；scale 1-5；1 = 轮询明显抢占 CPU 或写闪存导致失真，3 = 有轻微影响但已记录，5 = 采样轻量、测量开销可忽略且默认关闭；阈值 >= 4；证据为采样频率说明与开关对比。
- **Execution Notes**:
  - 用例矩阵：`r3rust/out/qa-20261211/cases/matrix.md`，共 **110 条**（功能 95：A 系统与转场 15、B 播放 16、C 曲库 14、D 搜索输入法 14、E 设置设备 10、F 持久化 8、G 异常兼容 18；性能 H 15）。
  - 夹具第二处缺陷：首轮基线文件名 `qa-r3player-baseline` 与进程名不一致，`killall r3player` 杀不掉，导致 smoke02 残留进程与 smoke03 并发，内核 OOM 杀掉 smoke03（`anon-rss:20216kB`）。已改为 `/usr/data/r3dev/qa/baseline/r3player`，并在 run.sh 增加残留清理、单实例断言与 `MemAvailable < 12MB` 前置拒跑。
  - adb 偶发 `error: closed`：语法自检加 3 次重试。
  - 该机 `pidof r3player` 不稳定（进程在跑也可能返回空），身份与单实例一律用 `ps | grep r3player` 判定；夹具 `run.sh` 末尾已输出 `instances=` 与 ps 行。
  - 残留双实例会真的触发内核 OOM（已记录 3 次，anon-rss 约 20MB 即被杀），因此每轮开始前必须确认“无 r3player 进程”再启动。
- **Completion Evidence**:
  - TR-02.1 通过：矩阵覆盖全部 9 个 Route、全部 Action（WifiSelect/WifiConnect/BtPair/BtLink 列为排除项并注明需授权）、后台任务与持久化字段；每条含优先级、步骤、预期与证据，无未定义步骤项。
  - TR-02.2 通过：同一脚本连续两轮 `rep-a` / `rep-b`——首帧 3088ms / 3014ms，字体加载 725ms / 674ms，帧数 89 / 85，draw 均值 10.6ms / 10.3ms，p95 均 18ms，max 125ms / 137ms，离散度可接受且每次均有 `identity.txt` 记录可执行文件路径。
  - TR-02.3 评分 4：采样每 250ms 只读 `/proc/<pid>/status` 与 `/proc/meminfo`，不写 `/usr/data`，默认关闭（仅在 `-Prof/-Trace/-Dump/-AllocLog` 或 `R3_MEM` 设置时启用）；两轮 draw 均值差 3%，未见采样导致的时序漂移。

## Task QA-03: 优化前性能基线与热点剖析
- **Status**: `completed`
- **Priority**: high
- **Depends On**: QA-02
- **Description**:
  - 在 baseline 二进制上固定真实曲库与独立样本，测量冷启动、扫描、首页、曲库首屏、长列表快滑/惯性、搜索、四个分类、页面转场、封面加载、点歌/切歌/seek、播放中滚动、设置/关于页和空闲。
  - 每场景至少 3 轮，保存逐帧日志和 `/proc` 采样；记录 draw 均值/p95/max、flip、select、FPS、操作到首帧/稳定帧时间、封面完成时间、RSS/VmData/Threads/MemAvailable。
  - 结合 `R3_ALLOC_LOG`、`R3_PROF`、smaps 和源码路径定位热点，形成按嫌疑和影响排序的优化候选；必要时做单场景对照实验。
- **Acceptance Criteria Addressed**: AC-4, AC-5, AC-6
- **Test Requirements**:
  - `rule` TR-03.1: 计划场景均有至少 3 轮有效数据和原始日志；无效轮次标注原因且不用于结论；证据为 `metrics-baseline.csv/json` 与日志索引。
  - `rule` TR-03.2: 基线包含至少启动、滚动、转场、搜索、封面、seek、播放中操作、空闲/内存八类；每项给出中位数与离散范围。
  - `rubric` TR-03.3: 热点结论的证据强度；scale 1-5；1 = 仅凭代码猜测，3 = 有耗时日志但未区分绘制/IO/等待，5 = 热点有场景、耗时/分配占比、对照数据和具体代码位置；阈值 >= 4；证据为 `baseline/hotspots.md`。
- **Execution Notes**:
  - 夹具 `perf-run.ps1` 定义 8 类场景、固定 UI 脚本；`perf-metrics.ps1` 解析逐帧日志与内存采样，输出 `metrics/metrics-baseline.csv` 与按路由拆分的 `metrics-baseline-routes.csv`。
  - 首轮采集因两个夹具缺陷作废并归档到 `runs/_invalid-20261211-2230/`：`-Settle` 与自动 `$settle` 同名互覆盖（播放态 70s 窗口被压成 20s）；每轮把 500KB `library.txt` 复制到 tmpfs 且不清理，累计 12.3MB，导致后续轮次 3/3 OOM。
  - 另修 adb 超时后 `Start-Job` 残留 `adb.exe` 导致后续 pull 卡死的问题，批跑外层加单轮重试。
  - 对照实验（同一二进制、同一脚本、只清空 `library.txt`）得到“有缓存 3.0s / 无缓存 1.57s 首帧”的启动差异，用于区分启动期曲库解析成本与字体/绘制成本。
- **Completion Evidence**:
  - TR-03.1 通过：8 类场景各 3 轮有效数据，24 个 `runs/base-*` 目录均含 `player.log`、`memory.csv`、`identity.txt`（可执行文件路径为 `/usr/data/r3dev/qa/baseline/r3player`）、`state.txt`；作废轮次原因已记录且不参与结论。
  - TR-03.2 通过：中位与离散范围见 `baseline/hotspots.md` 第 1 节，覆盖启动、扫描、滚动、转场（标签/页面）、搜索、封面、seek、播放中滚动与 70s 空闲内存。
  - TR-03.3 评分 4.5：H1 标签切换 993~1003ms（3/3 轮）与 `scroll` 同场景 7ms 中位形成对照，定位到 `LibHit::Tab` 置脏 + `build_views` 全量排序 + 每次比较重建拼音键；H2 启动 3.0s vs 1.57s 对照 + 四张快照 470ms；H3 首键 572~597ms vs 后续键 20~70ms；H4 RSS 30.3MB / MemAvail 6.5MB；证据与代码位置见 `baseline/hotspots.md`。

## Task QA-04: 宿主侧逻辑测试与多语言/预览检查
- **Status**: `completed`
- **Priority**: high
- **Depends On**: QA-02
- **Description**:
  - 运行现有 CUE 单元测试并补充边界用例：UTF-8 BOM、UTF-16 LE/BE、GBK、缺失 FILE/TRACK/INDEX、非法时间、0/负/超大 INDEX、多 FILE、无标题、END 与末尾轨道、CRLF、超长行。
  - 为可在宿主隔离的逻辑增加测试：拼音分词/简拼/首字母与用户词、滚动边界/橡皮筋/惯性、EQ 预放大与版本、状态文本解析/旧字段/损坏行、队列下标与随机/循环规则（能抽离多少测多少，不做大规模架构改造）。
  - 运行 render 全部场景与新增多语言样张，检查中文、英文、日文、韩文、泰文、符号、深浅主题及极端文本布局；记录差异与缺陷。
  - 执行 `cargo test`/`cargo clippy`（如可用）和交叉编译检查；宿主测试不能替代真机结论。
- **Acceptance Criteria Addressed**: AC-1, AC-2, AC-3
- **Test Requirements**:
  - `rule` TR-04.1: 现有与新增逻辑测试全部通过，或失败项已作为缺陷登记并在 QA-10 修复；每个失败有输入与断言输出。
  - `rule` TR-04.2: CUE 计划异常样本均有解析结果，不 panic、不死循环；证据为测试输出。
  - `rule` TR-04.3: render 全场景生成成功并逐张检查；异常布局/缺字/溢出登记到用例矩阵；证据为 PNG/PPM 与检查表。
- **Execution Notes**:
  - 主 crate 是 bin 目标，`cargo test` 会连带链接 `libre3eq`/`libminimp3`/`libasound`，容器没有 x86 静态版；因此建了无依赖测试壳 `r3rust/tmp/qa/cue-harness`（把 `cue.rs`/`gbk.rs`/`pinyin.rs`/`dict.rs`/`eq.rs` 原样编入），用 `r3rust/tmp/qa/cue-test.sh` 在 r3rust 容器里跑。
  - render 通过 `r3rust/tmp/qa/render.sh` 运行，需把设备字体（`default.otf`/`Korean.ttf`/`Thai.ttf`）拉回挂载到容器 `/usr/resource/fonts`。
  - 状态文本解析与队列规则嵌在 `Shell::apply_saved` / `Host` 内部，隔离需要改变所有权结构，按任务约定不做大规模改造，转入 QA-07 真机验证。
  - clippy 需临时 `rustup component add clippy`；结果为 1 个 deny 级 lint（`mut_from_ref`，登记 DEF-02）与 73 条风格告警。
- **Completion Evidence**:
  - TR-04.1：27 个宿主演生用例通过 26 个，唯一失败为 `cue::tests::time_parsing_rejects_overflow`（DEF-01），已登记并在 QA-10 修复。
  - TR-04.2：UTF-8/UTF-8 BOM/UTF-16 LE/BE/GBK/CRLF/无 FILE/无 INDEX/非法时间/多 FILE/END/无末行/20 万字符长行/超长 INDEX 均有解析结果且不 panic，唯一 panic 即 DEF-01 的溢出路径，证据 `r3rust/out/qa-cargo-test.log`。
  - TR-04.3：render 生成 39 个场景（含 `fonts_fallback`），逐张检查未发现缺字/溢出/遮挡；中文、日文、韩文、泰文、英文与符号全部经回退链正常出字，深浅主题一致。`ime_pinyin`/`library_search_pinyin` 与真机坐标核对一致。检查表见 `r3rust/out/preview/sheet1..3.png`。
  - 拼音：`nihao`→你好、`nh`→你好、`woaini`→我爱你、隔音符透明、limit 生效、超长输入不 panic；另记录 OBS-03（多音/误收字首字母偏移，如「棋」为 J）。

## Task QA-05: 真机系统桌面、锁屏、转场、快捷面板与电源交互
- **Status**: `pending`
- **Priority**: high
- **Depends On**: QA-03, QA-04
- **Description**:
  - 验证解锁/上滑、锁屏时钟与播放卡、桌面四图标/小组件/编辑态排序/组件上下移动/布局持久化。
  - 验证全部页面打开/返回/边缘返回、连续快速导航、转场中打断、后台/锁屏后恢复、Toast/HUD、空数据与扫描中状态。
  - 验证下拉快捷面板：亮度/音量滑块、Wi-Fi/BT 开关 UI、正在播放行、进度与播放控制。
  - 验证短按电源息屏/亮屏、长按 800ms 弹关机页、滑动取消；不执行最终关机。验证音量键/上一首/播放暂停/下一首等物理按键（设备具备时）。
  - 验证主题深浅切换、重启后布局/主题/亮度/音量恢复。
- **Acceptance Criteria Addressed**: AC-1, AC-2, AC-7
- **Test Requirements**:
  - `rule` TR-05.1: 对应用例逐条执行并截图/录日志，所有 P0/P1 用例通过；发现项有唯一缺陷 ID。
  - `rule` TR-05.2: 快速点击、转场打断、手势取消和电源弹窗取消后无“画面停在缩放快照/触摸无响应”；连续 20 次导航压力操作后仍可正常操作。
  - `rule` TR-05.3: 桌面布局与主题在重启后保持；证据为 home/ui 配置与重启后截图。

## Task QA-06: 真机播放、队列、进度、seek、歌词与异常恢复
- **Status**: `in_progress`（MP3/FLAC/WAV/CUE、暂停/切歌、指定 EOF 和部分坏文件已验证；seek、来源队列、完整模式/队尾、歌词/信息和随机 seek 未完成）
- **Priority**: high
- **Depends On**: QA-05
- **Description**:
  - 验证 MP3/FLAC/WAV 播放、暂停、上下首、进度拖动、点歌/切歌、顺序/列表循环/随机、来源队列（歌曲/专辑/歌手/文件夹/搜索/CUE）与 generation 切换。
  - 验证三处进度一致、seek ack/hold、暂停态拖动、CUE 相对时间、曲目结束自动续播、队列末尾行为、切歌后旧 ended 不顶掉新歌。
  - 验证歌词加载/滚动/手动后回中、歌曲信息、播放队列面板、无歌词/超长歌词/损坏 LRC。
  - 验证 0 字节、截断、扩展名伪装、无法解码、连续多首坏文件、播放中删除/挂载失效的软件等价场景、PCM underrun 恢复日志。
  - 用日志核对解码格式、采样率、声道、seek 落点、underrun、错误提示和连续失败保护；听感项只记录需人工确认。
- **Acceptance Criteria Addressed**: AC-1, AC-2, AC-3, AC-6, AC-7
- **Test Requirements**:
  - `rule` TR-06.1: 各格式与主要播放控制至少执行一次成功路径；随机 seek 100 次（可脚本批跑）记录成功/失败/超时，目标 >=99%，失败必须逐项分析。
  - `rule` TR-06.2: 来源队列、循环/随机、CUE 分轨和状态文件中的队列下标一致；无错歌、跳歌、进度回退或播完停在队尾不续播。
  - `rule` TR-06.3: 每个坏文件均不导致进程崩溃或卡死，连续 5 首失败后按既有设计停止并提示；之后切到正常文件可恢复播放。
  - `rule` TR-06.4: 播放期间无持续 underrun 风暴；如有单次恢复，日志包含重新 start 且进度继续；听感与 EQ 音色列为人工确认项。

## Task QA-07: 真机曲库、搜索、输入法、排序、索引与持久化
- **Status**: `in_progress`（真实库扫描、基础导航、首字母搜索、20 轮 RSS、损坏 state 和严格重启已验证；详情/排序/索引/完整输入法/历史与空库状态保护未完成）
- **Priority**: high
- **Depends On**: QA-06
- **Description**:
  - 在真实 5000+ 首曲库验证扫描/缓存/增量重扫、四分类、专辑/歌手/文件夹详情、播放全部/随机播放、返回位置恢复、迷你播放条。
  - 验证四种排序、字母索引、滚动条、边界橡皮筋、惯性、快速滑动、滚动中封面懒加载和封面缓存。
  - 验证字面子串、全拼包含、首字母前缀、高亮、空结果、搜索历史（去重/最新在前/10 条/单删/清空/重启保留）。
  - 验证输入法拼音全拼/简拼/自动分词/隔音符/候选翻页/空格提交/无候选上屏/英文/数字符号/取消/超长输入；覆盖搜索与 Wi-Fi 密码两个入口（只输入不保存网络）。
  - 验证 state.txt 的 cur/sel/pos/shuffle/repeat/vol/sort/sh/qidx 等字段、原子写入、旧格式/缺字段/损坏行恢复、大队列下标和重启续播。
- **Acceptance Criteria Addressed**: AC-1, AC-2, AC-3, AC-6, AC-7
- **Test Requirements**:
  - `rule` TR-07.1: 真实库扫描完成后数量、分组、CUE 展开数与缓存一致；搜索 `dzq`、`love` 等已知样例结果与 DEV-BOARD 基线一致或差异有数据解释。
  - `rule` TR-07.2: 20 轮“进入长列表→快速滚动→返回→重进”后无整屏空白、索引碎裂、封面错配或触摸错位；内存满足 AC-6 的阶段要求。
  - `rule` TR-07.3: 输入法计划用例全部有候选/上屏结果，无错误分词、候选不可达或键盘遮挡；重启后搜索历史和排序保持。
  - `rule` TR-07.4: 损坏/截断/旧版 state 不导致崩溃，空曲库不覆盖有效状态；恢复后曲目、队列、位置和音量符合既有语义。

## Task QA-08: 真机设置、EQ、显示、声音、网络、蓝牙、电池、存储与关于
- **Status**: `in_progress`（设置根页/声音页仅有部分证据；亮度/音量、主题、网络详情、电池/存储/关于等未完成）
- **Priority**: high
- **Depends On**: QA-07
- **Description**:
  - 验证设置根页与 Wi-Fi/蓝牙/显示/声音/电池/存储/关于二级页的布局、滚动、返回和实时刷新。
  - 验证亮度（含最大值钳制）、音量、深色模式、EQ 开关/五段增益/预设/预放大、eq.conf 持久化与播放线程 version 更新；不做音色主观结论。
  - 非破坏性验证 Wi-Fi/BT 状态读取、扫描列表、开关 UI、已保存网络显示；不新增/删除网络、不配对、不真实连接新设备。记录系统命令失败、超时和休眠状态。
  - 验证电池/存储/时钟/关于字段、刷新频率、无卡/异常挂载显示；验证连接页工具入口。
  - 验证快速往返设置、扫描中退出、EQ 拖动中切页等边界。
- **Acceptance Criteria Addressed**: AC-1, AC-2, AC-3, AC-7
- **Test Requirements**:
  - `rule` TR-08.1: 每个设置页与工具页均有截图和实际值核对；亮度/音量/EQ/主题重启后保持，硬件值在合法范围。
  - `rule` TR-08.2: Wi-Fi/BT 页面在关闭、开启、扫描超时/无设备等情况下不卡死、不无限转圈、不反复误触发；未执行的连接/配对项明确标注。
  - `rule` TR-08.3: 关于页停留和快速进出无持续内存增长或异常 CPU 占用；数据刷新与 `/proc` 实际值一致（允许采样误差）。

## Task QA-09: 边界样本、异常场景、格式兼容与重启恢复专项
- **Status**: `in_progress`（空/非音频目录、部分坏文件、异常 CUE、损坏 state 和一次严格 adb reboot 已完成；0 字节直接播放、坏封面视觉、扫描中重启/播放中重启等未覆盖）
- **Priority**: high
- **Depends On**: QA-08
- **Description**:
  - 使用独立测试目录构造：0 首/空目录、仅非音频文件、超长路径与 Unicode/空格文件名、超长标题/歌手/专辑、无标签、无封面、损坏/超大/渐进式 JPEG、异常 PNG、损坏 CUE、异常 LRC、损坏封面缓存等。
  - 构造不同采样率/声道/时长的音频（受工具可用性限制）、极短音频、截断文件、错误扩展名；记录无法生成的样本及原因。
  - 构造缺失/空/截断/非法行/旧字段/大队列状态文件，验证备份、隔离、恢复和重启；测试存储只读或写入失败时不得崩溃。
  - 执行 adb reboot、播放器重启、扫描中重启、播放中重启；核对状态恢复且不自动出声。
  - 对物理拔卡/断电/关机末端做代码路径审查并明确未执行的残余风险，不伪造结果。
- **Acceptance Criteria Addressed**: AC-2, AC-3, AC-6, AC-7
- **Test Requirements**:
  - `rule` TR-09.1: 独立样本清单中的每个已生成样本均有扫描/播放/绘制结果；无法生成的样本有原因和替代验证。
  - `rule` TR-09.2: 所有异常输入下进程存活或按既有错误策略安全退出，无 OOM/看门狗重启；异常后正常样本可播放。
  - `rule` TR-09.3: 至少完成 3 次 adb reboot/进程重启恢复（含一次播放中、一次扫描中），状态文件保持有效；物理操作残余风险写入报告。

## Task QA-10: 修复已确认的功能缺陷并逐项回归
- **Status**: `in_progress`（DEF-01～12 已处置；DEF-12 由 c12 soak 发现并在 c13 定点回归，仍需完整 2h；DEF-10 未捕获原故障，DEF-11 未做热插拔，TR-10.3 的独立“修复后优化前”二进制未完整形成）
- **Priority**: high
- **Depends On**: QA-09
- **Description**:
  - 汇总 QA-04~09 的缺陷，按 S1 崩溃/数据损坏、S2 主功能不可用、S3 体验/边界、S4 建议分级。
  - 对每个 S1/S2 建立最小复现，先确认根因再修改；S3 按影响和风险决定是否本轮修复，未修复项进入风险清单并需用户确认保留。
  - 修复保持产品行为兼容；若必须改变用户可见行为或持久化格式，先请求确认。
  - 每项修复执行原复现用例、相邻功能回归和交叉编译/真机验证。
  - 修复后重新测量关键性能场景，得到“修复后、优化前”基线，避免把缺陷修复与性能优化混为一谈。
- **Acceptance Criteria Addressed**: AC-1, AC-2, AC-3, AC-7, AC-9
- **Test Requirements**:
  - `rule` TR-10.1: 所有 S1/S2 缺陷均关闭并有修复前后证据；每个修复关联缺陷 ID、diff 和回归用例。
  - `rule` TR-10.2: 修复未引入新的 S1/S2 问题；若回归发现新问题，并入缺陷队列重新验证。
  - `rule` TR-10.3: 形成优化前最终二进制与 `metrics-preopt`；与 QA-03 原始基线的差异有说明。

## Task QA-11: 性能优化第一批——渲染、列表、文本与重复劳动
- **Status**: `in_progress`（排序键/分类复用/拼音索引已落地并有三轮 A/B；tab p95 与 max 明显改善，但 AC-5 的 ≥15% 中位或内存目标及 search 中位回退门槛未通过）
- **Priority**: high
- **Depends On**: QA-10
- **Description**:
  - 只从 QA-03/QA-10 的证据选择热点，例如：每帧重复格式化/分配、重复过滤/排序/路径处理、列表行与封面无效重绘、快照/背景缓存失效、clip/blit 热点、搜索/拼音重复计算、轮询导致的无效 dirty。
  - 可进行中等规模内部重构，但不改变 UI 布局、手势语义和公开产品行为；保持字形预算与滚动补字策略。
  - 每批改动保持小步可回退，记录单项 diff；同机同脚本复测对应场景和相邻场景。
- **Acceptance Criteria Addressed**: AC-4, AC-5, AC-7, AC-9
- **Test Requirements**:
  - `rule` TR-11.1: 每项优化有 before/after 中位数、p95/max 和至少 3 轮原始数据；目标场景耗时下降 >=15%，或达到预先记录的预算；未达标项回退或说明。
  - `rule` TR-11.2: 相邻页面和手势回归通过；非目标场景 draw 中位回退 <=5%、p95 <=10%，无新增掉帧/缺字/错行/封面错配。
  - `rule` TR-11.3: 无新增无界缓存或每帧持久化写；默认日志行为不变。

## Task QA-12: 性能优化第二批——资源加载、后台调度与内存峰值
- **Status**: `in_progress`（c11 的 20 轮 Home/Library 往返 retained RSS +2496KB、线程稳定，仅满足 TR-12.3 的该子项，未含搜索；未取得 ≥15% 或 ≥3MB 的资源/峰值改善，播放 seek/underrun 回归不完整）
- **Priority**: medium
- **Depends On**: QA-11
- **Description**:
  - 依据数据处理封面解码排队/重复请求、扫描与 CUE 解析 IO、状态文件写入、播放进度轮询、线程唤醒、缓存容量与大缓冲区峰值。
  - 保持 DECODE_LOCK、后台优先级、封面/曲库缓存上限、字体 mmap 和 generation 等既有安全约束；如需调整容量，必须给出内存与命中率依据。
  - 对播放相关改动额外验证 MP3/FLAC/WAV、seek、自动续播和 underrun，避免 CPU 优化导致音频卡顿。
- **Acceptance Criteria Addressed**: AC-4, AC-5, AC-6, AC-7, AC-9
- **Test Requirements**:
  - `rule` TR-12.1: 至少一项资源/内存指标改善 >=15%，或 RSS 峰值降低 >=3MB，或在相同功能下消除明确的周期性分配尖峰；数据来自同条件 A/B。
  - `rule` TR-12.2: 播放/seek/切歌/续播和封面加载回归通过，无 underrun 增加、封面长期不出、扫描卡死或状态文件膨胀。
  - `rule` TR-12.3: 20 轮反复进出页面与搜索后 retained RSS 增长 <=3MB，线程数稳定，无 OOM。

## Task QA-13: 最终全量回归、重启验证与长时间稳定性
- **Status**: `in_progress`（c13 指定脚本 2h soak、dmesg 和播放/设置冒烟已完成；单次重启后早期“不自动出声/无音频 fd/断点保留”已验证，原进程点击续播尚未有效验证；全量 P0/P1 未达 100%，扫描/播放中重启与累计 3 次恢复未完成）
- **Priority**: high
- **Depends On**: QA-12
- **Description**:
  - 对最终二进制重跑全部 P0/P1 用例、全部缺陷原复现路径、性能对比场景和一次 adb reboot 后恢复。
  - 执行 DEV-BOARD 要求的 2 小时连续播放（可叠加周期性列表滚动/搜索/页面切换），定期采集内存、线程、播放进度、underrun 和错误日志。
  - 稳定性结束后再跑一次核心功能冒烟，确认没有资源耗尽或延迟故障。
  - 若时间不足或设备不可用导致 2 小时未完成，将任务标为 blocked 并如实记录，不得宣称稳定性验收通过。
- **Acceptance Criteria Addressed**: AC-1, AC-2, AC-3, AC-5, AC-6, AC-7
- **Test Requirements**:
  - `rule` TR-13.1: P0/P1 回归通过率 100%，所有已修复缺陷无复现；若出现新问题，修复后重跑受影响范围及全量 P0/P1。
  - `rule` TR-13.2: 2 小时播放期间无 OOM、崩溃、看门狗重启、持续 underrun 或进度停滞；内存无持续增长趋势，峰值目标 <32MB anon-rss（若未达须有风险评估）。
  - `rule` TR-13.3: 重启恢复与稳定性后的核心冒烟通过；证据为完整日志、内存曲线和最终 MD5。

## Task QA-14: 恢复测试环境、审计差异并输出完整报告
- **Status**: `in_progress`（设备正式路径与配置已恢复基线并重启验证，c13/基线二进制和源码清单已归档，报告已更新；最终独立复核与证据索引尚未完成。部分早期开发调试脚本仍保留，未宣称零残留）
- **Priority**: high
- **Depends On**: QA-13
- **Description**:
  - 清理独立测试音频/CUE/封面和设备临时脚本，按需恢复 state/library/eq/home/ui 配置、搜索历史、桌面布局、排序和 Wi-Fi/BT 开关状态；保留报告所需日志到 `r3rust/out/qa-20261211/`。
  - 审计最终 `git diff`，逐项说明属于缺陷修复、性能优化或测试可观测性；确认没有夹带新功能，不提交 git、不跑 AOCI 维护。
  - 生成 `docs/QA-2026-12-11-全量测试与性能报告.md`：测试范围与排除项、环境/版本/方法、用例矩阵与结果、缺陷和风险、优化前后指标、回归与稳定性、未覆盖项、发布建议、复现命令和证据索引。
  - 对未解决的 S3/S4、需人工听感、物理拔卡/断电/真实网络与蓝牙配对等残余风险单独列明。
- **Acceptance Criteria Addressed**: AC-4, AC-8, AC-9
- **Test Requirements**:
  - `rule` TR-14.1: 配置恢复后与备份逐项核对（时间戳导致的正常播放位置变化需说明），无线开关状态恢复，真实曲库文件哈希/数量未变。
  - `rule` TR-14.2: 最终 diff 每一项都有缺陷 ID、性能证据或测试用途；无未说明的新用户功能。
  - `rubric` TR-14.3: 报告完整性与可复现性；scale 1-5；anchors 见 AC-8；阈值 >=4；证据为报告、原始数据索引和第三方复核所需命令。

## 当前验收判定（2026-12-12，c12）

| AC | 判定 | 依据 |
| --- | --- | --- |
| AC-1 | **不通过** | 110 项矩阵中仍有大量 P0/P1 未覆盖或仅部分；未达到全部 P0/P1 覆盖与通过 |
| AC-2 | **部分达成** | 主要格式、播放控制、真实库、异常输入和重启有定向证据；完整队列/seek/歌词/设置/搜索细节未完成 |
| AC-3 | **部分达成** | DEF-01～12 已逐项登记，DEF-03 的“空闲覆盖断点”和 DEF-09 指定 MP3 路径已关闭，DEF-12 经 c13 2h 验证；DEF-10 未捕获原故障，DEF-09 其他格式/队尾及 DEF-11 热插拔边界仍需保留，不能宣称所有相邻回归完成 |
| AC-4 | **不通过，仅部分达成** | 8 类初始基线及 tab/search/playback 的同环境三轮 A/B、逐帧日志和 CSV 已完成；seek、封面可见延迟、underrun、设置 CPU 等计划指标仍缺完整 before/after，不能称“所有指标均有前后数据” |
| AC-5 | **不通过** | 无两项热点中位或峰值内存 ≥15% 改善；search 中位 +18.8% 超过 ≤5%。其 p95 +5.6% 符合 ≤10%，playback 门槛通过，但不改变总体结论 |
| AC-6 | **部分达成** | c13 2h soak 无 OOM/崩溃/持续停播，RSS 无持续增长且峰值 28372KB（<32MB）；c11 Home/Library 20 轮 +2496KB 满足该子项。未含搜索组合，soak MemAvailable 最低 7152KB，低内存风险未解除 |
| AC-7 | **未完整达成** | c13 指定脚本 2h soak 与结束后核心冒烟通过；单次重启早期空闲检查通过，但原进程点击续播、全量 P0/P1、扫描中重启、播放中重启与 3 次恢复未完成 |
| AC-8 | **基本达成（有残留说明）** | 正式二进制和 state/library/eq/home/ui 已恢复并核对 MD5，曲库 5015 首未变，样本与 `/tmp/qa-*` 已清理；早期开发调试脚本和 `qa-original`/`qa/baseline` 备份仍保留，无线未做改动后的重新连接测试 |
| AC-9 | **待最终独立复核** | 报告、矩阵、缺陷与差异清单已包含 c13 soak/恢复数据；需做最后一致性检查和证据索引，不宣称覆盖完整 |
