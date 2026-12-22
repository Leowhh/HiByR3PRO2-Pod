# 实施任务：R3 满帧与触控跟手优化

**r95 离线进展**　已补充输入解析、后台写入、缓存与页面生命周期测试、交互统计和六类轨迹，已构建 MIPS 候选。见 [离线证据与未验收项](R95-OFFLINE.md)。下列 AC 及真机任务未勾选。

本文件是实施队列，不代表已完成。每个任务完成时必须填写 Completion Evidence；不得把“代码已写”或“编译通过”写成真机验收通过。

**2026-12-14 交接：** 继续工作前先读 [HANDOFF-20261214.md](HANDOFF-20261214.md)，其中记录最后 r94、设备已停止且五项配置已恢复、有效/无效压力轮、未达标项、构建与 QA 陷阱及下一步顺序。

## 监控与数据契约（所有任务共用）

`R3_PROF=1` 时输出两类数据，默认关闭高频逐帧日志：

1. `uxframe`：`seq, now_ms, since_last_present_ms, wake_reason, input_events, input_backlog, input_to_draw_us, draw_us, present_us, total_us, dropped_vsync_estimate, route, animating, dirty_regions, visible_rows, glyph_rasterized, glyph_placeholder, art_recv, art_pending, art_bytes, text_rows, snap_bytes, rss_kb, threads`。
2. `uxtask`：`now_ms, phase, name, start_us, duration_us, result/generation, bytes_or_items`。覆盖 `search_build/pinyin/sort/groups`、`state_save/tmp_write/rename`、`poller`、`font_raster`、`row_layout`、`cover_decode/resize`、`snapshot_copy`、`app_sync`。

约束：

- `dur` 仍按既有汇总脚本定义为绘制毫秒，新增 `total_us` 和 `present_interval_ms`，不得混用。
- 事件时间使用 `InputEvent.time`（`timeval`）与 `CLOCK_MONOTONIC`；没有可靠时间时显式标记 `event_time_valid=0`，不得伪造。
- `R3_PROF` 开销必须有“同二进制 prof 开/关”对照；正式 AC-5 性能轮仍只使用既有轻量 `-Prof` 或经验证开销可忽略的等价模式，禁止 `-Dump`、`R3_MEMPROF`、`R3_LIBPROF`。
- 原始日志不得只保留聚合值；每轮保存逐帧 CSV、run 身份、配置哈希、脚本和状态。

---

## Task 1：冻结基线、精确帧时钟与输入时间证据

**Status:** in_progress  
**Priority:** high  
**Maps AC:** AC-2、AC-3、AC-5  
**Depends:** 无

### 实施点

1. 只读确认 fb0 精确时序/模式、输入设备节点、`InputEvent` 时间、ABS 坐标范围与上报率；不修改内核或系统配置。
2. 在 [main.rs](../../../r3rust/player/src/main.rs) 的主循环、input 读取、`shell.draw`、`fb.flip` 周围补齐单调时钟和分阶段计数；保留旧 `frame/phase` 行供 `ac5_summary.py` 使用。
3. 记录 12ms 节流的实际唤醒、绘制跳过、pan 间隔和 `needs_frame` 原因；确认 `FBIOPAN_DISPLAY` 是否阻塞/等待，不能把 pan 时间直接称为物理扫描完成时间。
4. 从现有 QA 脚本选择并冻结四类轨迹：拖动+惯性、专辑滚动+封面、搜索+结果滚动、首页/详情/播放页往返+seek。记录每段 `interaction_id` 和交互起止，空闲等待不计入严格零掉帧分母，但单独列出。
5. 用原始 baseline 和当前工作区候选各跑至少 3 轮，保存逐帧分布、长任务 Top 20、输入积压和资源曲线。此任务只允许增加诊断，不允许改变手势/绘制行为。

### Test Requirements

- **rule**：同一输入文件回放时事件时间与序号可复现；`uxframe` 每行字段完整，旧 AC-5 汇总脚本仍能解析 `frame ... dur`。
- **rule**：基线报告分别给出全路由和交互段的帧数、>16.1/>33/>50ms 数量、P50/P95/P99/max，以及 input→pan 延迟；不得用空闲 `select 200ms` 充当帧间隔。
- **rubric**：归因可信度 0–4，达到 3 分：至少 80% 的 >33ms 帧能对应到具体阶段/任务或明确标为 present 等待；剩余无法归因项有下一步证据方案。

### Completion Evidence

未完成正式验收。截至 r75/r80 的已知事实：

- fb0 实测仍为 480x720、virtual 480x1440、16bpp、stride 960；`pixclock=30634200`、margins `40/80/40/40`，由 610x810 算出的名义周期为 16129µs。没有内核 jzfb 驱动源码或外部光子测量，不能断言实际 vsync 机制。
- r75 歌曲滚动短轮（`r3rust/out/qa-ux-20261213/runs/ux-r75-long/`）：窗口内 396 帧、388 intervals，P50 16234µs、P95 16272µs、max 32495µs；`>16129µs=387`、`>33ms=0`、`>50ms=0`；input→flip P95 31536µs、max 39090µs。该轮达到本任务的输入→flip 门限，但不满足严格零 `>16.129ms`，且不是每场景 3 轮×300 帧的正式 A/B。
- 上述 CSV 的全帧统计另含手势间 idle/transition，不能与交互窗口混用；后续必须按明确 interaction id 分段。
- r72 的 flip-based gate 实验 P95 恶化到约 32.5ms，已删除，不采用。`R3_UX_FRAME=0` 先前也未改善长尾。
- 尚未完成四场景正式 baseline/candidate 交替、20 轮内存压力和真人 AC-4 评分；不得勾选 AC 或填写“通过”。

---

## Task 2：修复输入批次、绝对坐标和速度采样

**Status:** pending  
**Priority:** high  
**Maps AC:** AC-1、AC-2、AC-4  
**Depends:** Task 1

### 实施点

1. 修改 [main.rs](../../../r3rust/player/src/main.rs#L1722-L1860) 输入解析：按 `EV_SYN` 聚合 down/move/up；移除 `clamp(-80,80)` 后再累加出 `last_x/last_y` 的路径。
2. 对 `ABS_MT_POSITION_X/Y` 保存驱动绝对坐标；只有确认设备使用相对协议时才走有界相对增量兼容路径。处理重复坐标、缺失 XY、tracking id 与 `BTN_TOUCH` 重复语义。
3. 同一批次内只向手势状态机提交必要的位置变化，但保留每个带时间戳的样本用于速度；不能因“只发布最终位置”丢失最后一帧速度。
4. 在 [shell.rs](../../../r3rust/player/src/shell.rs#L2175-L2348) 把 `mv/up` 的时间来源切换为事件时间（或明确的注入时间），使用最近 80–120ms 的有效样本计算速度；剔除与上一有效样本间隔异常、坐标跳变超过设备合理范围的样本。
5. 输入积压达到上限时丢弃过期的中间 move，但不能丢弃 up/cancel；记录丢弃数和最终坐标，不允许无限队列。
6. 新增 `R3_UX_INPUT=0` 回退旧路径，默认新路径；旧路径仅用于对照，不与新路径混合计算。

### Test Requirements

- **rule**：宿主测试覆盖单批 dx=200、连续多批累计 500、快速反向、重复 SYN、缺 XY、up 与最后 move 同批、tracking/BTN 重复 down；最终坐标与输入绝对轨迹一致，up 恰好一次。
- **rule**：速度测试覆盖匀速慢拖、快甩、停顿后抬起和异常 2 秒间隔；停顿后的速度归零或显著衰减，不得产生超远 fling。
- **rule**：真机每类轨迹至少 100 次 move 事件，`input_backlog` 不持续增长，最终 up 坐标与驱动记录一致；无单次位移被截断造成的累积误差。
- **rubric**：跟手性达到 AC-4 的 3 分以上，并有同轨迹新旧坐标差/帧序列证据。

### Completion Evidence

部分实现，未完成正式验收：

- `motion::TouchVelocity` 已统一 Shell/MOVE/UP 的 100ms 事件时间窗口，覆盖停顿、反向、重复样本、时钟回退和异常跳点；4 个真实单元测试已在设备测试 harness 通过。
- 主输入路径已要求新 DOWN 提供 X/Y，并在 UP 时取消等待中的 DOWN；缺失坐标的完整真实 `main.rs` 解析器仍未抽成可测模块，镜像状态机测试不算正式覆盖。
- 输入法“取消”原先只在绘制中出现，`key_rects` 不含它；r76/r78 已修复 DOWN 命中并通过 3 个 InputService 单元测试。真机日志确认 `press=Cancel`、UP `outcome=1`，连续 framebuffer 确认面板关闭。
- 注意：`cat /dev/fb0` 从偏移 0 读取，不跟随当前 `yoffset`；双缓冲下可能抓到旧帧。UI 截图必须按当前 yoffset 读取或确认两块缓冲，不能据单张旧图判定功能失败。
- 尚未完成方向锁/边缘 cancel 的完整宿主测试、100 次 move 积压验证、物理手指到光子测量和真人评分。

---

## Task 3：统一按压反馈、方向锁、取消与 iOS 风格惯性

**Status:** pending  
**Priority:** high  
**Maps AC:** AC-1、AC-2、AC-4  
**Depends:** Task 2

### 实施点

1. 在 [shell.rs](../../../r3rust/player/src/shell.rs#L2081-L2348) 和 [app.rs](../../../r3rust/player/src/shell/app.rs) 明确手势仲裁：`Pending → Tap/Click 或 VerticalScroll 或 HorizontalEdge/ItemGesture → Cancelled`。方向确认后本轨迹不反复切换；边缘返回优先级高于列表横向操作，但不能在垂直滚动起手时误抢。
2. 将 pressed 状态改为 down 即可绘制，而不是等 up；滚动超过 touch slop、触摸取消、边缘接管、转场开始或 up 后立即清除。按压视觉使用时间/进度驱动，避免为每个控件创建动画对象。
3. 调整 [motion.rs](../../../r3rust/player/src/motion.rs) 的 `ScrollState::start/mv/up/tick`：
   - 拖动直接映射绝对位置；
   - 低速度或小位移按点击处理，不生成惯性；
   - 边界橡皮筋保持阻尼并在 release 后使用真实时间回弹；
   - fling 使用近期速度、可预测的速度上限和与 62Hz 无关的减速度；
   - 每帧最多推进到当前真实时间，避免后台卡顿后一次跳完或追帧过头。
4. 对齐 [library/mod.rs](../../../r3rust/player/src/shell/apps/library/mod.rs#L854-L1077)、[player.rs](../../../r3rust/player/src/shell/apps/player.rs)、[home.rs](../../../r3rust/player/src/shell/apps/home.rs) 的按下/移动/取消接口；保持现有 Rect、点击区域和 `Action` 语义。
5. 进度拖动仍只在抬手后 seek；拖动中显示本地 preview，不持续发送 seek。快速返回/页面销毁必须取消旧手势和旧动画。
6. 保留 `R3_UX_GESTURE=0` 旧状态机回退；不得改变搜索历史、播放队列和持久化格式。

### Test Requirements

- **rule**：宿主状态机测试覆盖 down→up 点击、down→move 取消按压、垂直/水平方向锁、边缘返回、cancel 后无 click、页面退出后旧 tick 不写位置、低速度无 fling、边界回弹收敛。
- **rule**：动画测试用 16.1/33/100ms 步进验证终止位置只取决于真实时间和初始状态；100ms 卡顿后不得越过内容边界或产生无限动画。
- **rule**：真机验证歌曲行、专辑卡片、播放/上下首/进度、桌面图标和边缘返回，无滚动后误触、无一次触摸多次 action。
- **rubric**：AC-4 五项每项至少 3 分；慢拖、快甩、点击取消和边缘返回均有轨迹与截图/帧序列。

### Completion Evidence

待完成。

---

## Task 4：移出或分片化状态保存、设备轮询、搜索与排序长任务

**Status:** pending  
**Priority:** high  
**Maps AC:** AC-2、AC-3、AC-5  
**Depends:** Task 1；可与 Task 2/3 并行调查但不得修改同一函数段落

### 实施点

1. [shell.rs](../../../r3rust/player/src/shell.rs#L1049-L1106) `persist_tick`：仅 dirty 时写；动画、拖动和 fling 期间延迟非关键保存，静止后再执行。`state.txt.tmp` 写入/rename 若仍超过帧预算，交给单后台 writer 串行执行，使用最新完整快照和代际号，避免旧状态覆盖新状态；不跨线程共享 `Shell`。
2. [main.rs](../../../r3rust/player/src/main.rs#L719-L814) `Poller::refresh`：拆分 CPU/内存/电池/存储/网络读取；关于页不可见时停止高频采集，可见时按内容变化和 1–2s 节奏降频。任何 `popen`、文件读取或网络命令不得在触摸/动画帧内同步等待。
3. [library/mod.rs](../../../r3rust/player/src/shell/apps/library/mod.rs#L500-L599)：
   - 为 `tracks_revision + query + tab/scope + sort` 建立结果代际；
   - 输入变化取消防旧任务或丢弃旧代结果；
   - 普通子串、拼音键、排序和 section 索引尽量增量复用；大列表分批构建，每批设置严格时间/条数预算，先显示已有明确结果和轻量 loading，不阻塞输入；
   - 后台只生成纯数据 `ViewSnapshot`（`Vec<usize>`、sections、计数和 revision），通过有界 channel 发布，UI 线程一次性验证 revision 后替换，不在绘制线程执行拼音全表扫描。
4. 避免每帧 `hist.clone()`、全量 group rebuild 和重复 `sort_songs`；缓存键必须包含曲库 revision、查询、scope、tab、sort 和宿主设置。
5. 为慢存储/搜索任务设置取消与队列上限；后台结果过期直接丢弃，不阻塞下一次查询。新增 `R3_UX_INDEX=0` 回退同步路径。
6. 不减少搜索结果，不为了速度跳过拼音匹配或改变排序规则。

### Test Requirements

- **rule**：宿主测试用 5015 条真实曲库的脱敏结构/临时 fixture 验证空查询、中文/英文/拼音、scope、排序和连续 20 次查询；新旧结果集合、顺序和 section 完全一致，旧代结果不能覆盖新查询。
- **rule**：注入一次慢速状态写入/慢设备读取时，UI 线程无同步等待；动画期间不发生非必要保存。
- **rule**：真机 `uxtask` 显示搜索/排序/保存/轮询不再产生 >16.1ms 的交互段阻塞；若底层 I/O 无法取消，必须有线程归属和端到端证据。
- **rubric**：后台快照并发安全 0–4 分达到 4 分：单一写者、明确 revision/release 发布、有界队列、取消/过期丢弃、无 UI 数据竞争。

### Completion Evidence

部分实现，未完成正式验收：

- 歌曲视图计算已统一到 `group.rs`，排序键/section 复用预计算；`ViewCancel` 使用 MIPS32 可用的 `AtomicU32`，完整 u64 generation 仍用于结果身份。
- 312 个“查询×sort×scope”组合、130390 个字段对照与旧实现等价测试通过；已分别使用 c337 缓存和从 `/usr/data/r3dev/qa-original/library.txt` 拉回、MD5 为 `c69ab32fe49bd2dc0e0faf6174d01b5c` 的原始 c69 曲库（均为 5015 tracks）复跑。c69 轮次旧实现总耗时 1503034µs、新实现 1434420µs 仅为该测试累计值，不能当作真机每帧收益。
- 结果身份统一为 `SongViewId { generation, revision, query, scope, sort }`；发布裁决必须比较完整 ID（含 generation），缓存失效比较则必须忽略 generation。r78 曾因把 generation 纳入 `same_view` 而每帧重启搜索并清空列表，r79 已修复并有 QA 回归断言。
- r80 真机日志确认专辑 scope 的 gen3=51 首、返回后 gen4=5015 首均成功发布；当前列表完整。旧 framebuffer 截图曾误报“永久 loading”，不得作为功能失败证据。
- 连续 20 代真实 worker 的晚到/取消/panic/Drop 状态机测试仍未完成；当前 20 代测试覆盖的是纯 ID 裁决，不是线程生命周期。
- 设备全量单元测试最终为 **39/39 通过**（1.34s）。首次 38/39 的唯一失败是 ID3 测试常量把 `0x1f76` 的 syncsafe 值误写为 4022（实际 4086）；只修正了测试期望，未改生产解码逻辑。该结果覆盖既有单元测试，不等于 AC-1/AC-4 的完整真机手势验收。

---

## Task 5：降低每帧绘制成本并校准呈现节奏

**Status:** pending  
**Priority:** high  
**Maps AC:** AC-2、AC-3、AC-4  
**Depends:** Task 1、Task 4 的阶段数据；先做证据支持的项

### 实施点

1. [main.rs](../../../r3rust/player/src/main.rs#L2091-L2165)：依据 Task 1 的真实 pan/刷新行为，将固定 12ms 节流改为“按显示周期和输入到达调度”的实验路径。禁止忙等；若 pan 已等待 vsync，则避免一周期重复提交。`R3_UX_FRAME=0` 保留旧节奏。
2. [library/draw.rs](../../../r3rust/player/src/shell/apps/library/draw.rs#L318-L404)：在现有可见行裁剪基础上增加行绘制缓存/复用，缓存键至少包含 `track revision、宽度、字号、主题、按压/选中、封面版本、滚动亚像素状态`。滚动位移只改变 blit 目标，不重复 ellipsize、拼接字符串、生成占位图和绘制静态背景。
3. [font.rs](../../../r3rust/player/src/font.rs#L240-L329)：保留并验证每帧字形预算；将排版测量结果与字形光栅化分开，避免 pending 文本每帧重新测量/构造。新字形分帧补齐，不用长期空白冒充优化。
4. [library/mod.rs](../../../r3rust/player/src/shell/apps/library/mod.rs#L683-L748)：封面按可见行和运动方向预取，限制在途数量；快速滚动时优先最终可见项，离开视口的结果按 key/revision 丢弃或进入有界 LRU。`thumb_index` 的线性 `position` 查找改为有界 map/队列，但保持尺寸和 key 隔离。
5. [shell.rs](../../../r3rust/player/src/shell.rs#L2544-L2632) 与 [chrome.rs](../../../r3rust/player/src/shell/chrome.rs)：静态 chrome、列表背景、播放页背景和路由快照按 revision 失效；只在 dirty 时重建。转场尽量复用已有快照，但不在滚动/动画中做大屏复制或缩放。
6. 对 RGB565 blit、圆角/渐变和全屏 dim 做耗时排序；只对证据中最贵且语义不变的区域实施脏矩形/局部缓存。不得用降低分辨率、减少封面或跳行来满足指标。

### Test Requirements

- **rule**：同一批页面的新旧渲染输出在稳定态逐像素一致，或仅有明确记录且获批的按压/动画差异；不得出现错封面、错标题、越界、残留上一页或空白行。
- **rule**：缓存失效测试覆盖主题、字体、曲库 revision、搜索/scope、选中/按压、尺寸和封面到达；任一变化后无陈旧内容。
- **rule**：四类场景达到 AC-2 的零 >16.1ms 交互呈现间隔、零 >33ms 长帧；若未达到，保留逐帧证据并把未解决瓶颈列入 Task 7，不得通过修改统计段隐藏。
- **rubric**：绘制效率 0–4 分达到 3 分：可见行无重复字符串排版/占位图生成，静态区域有明确缓存版本，缓存命中/字节可观测，且收益由真机数据支持。

### Completion Evidence

待完成。

---

## Task 6：缓存容量、任务生命周期与内存稳定性

**Status:** pending  
**Priority:** high  
**Maps AC:** AC-3、AC-5  
**Depends:** Task 4、Task 5

### 实施点

1. 为 `row_text`、`py_keys`、`thumbs`、`art`、`art_order`、`art_pending`、`glyph cache`、`snap_cache/last_frames`、搜索结果和后台 channel 建立统一容量/版本统计。
2. 修复 `poll_art` 中失败结果不进入 `art_order` 却 `art.insert` 的潜在无界增长：失败键也要纳入独立有界 negative cache 或明确的有限重试策略。
3. 页面退出/查询代际变化/曲库重载/内存压力时取消或清理对应任务；保留当前播放页和桌面所需最小集合，避免一进一出就全量清空导致反复长帧。
4. 保持此前 m4 `maybe_trim_memory`、JPEG DC 失败重试和图片上限；新增缓存纳入同一内存预算，不另起无界线程。
5. 在 `debug_mem_line` 和 `uxframe/uxtask` 输出各主要缓存条目/字节、队列深度、丢弃/淘汰计数；不默认打印逐封面诊断。

### Test Requirements

- **rule**：容量测试持续插入超过每类上限的数据，条目数和估算字节不超过设定上限；失败封面键、过期搜索结果和离开页面的任务同样被淘汰/取消。
- **rule**：20 轮页面往返+搜索+滚动后，末 10 轮 RSS 极差 `<=512KB`、线程差 `<=1`、后台队列回落到 0 或有界常驻；若音频导致 RSS 正常波动，需用无音频对照区分。
- **rule**：低内存 trim 后当前页面和播放状态有效，下一次显示可恢复；无 use-after-free、错误封面或丢失当前曲目。
- **rubric**：资源可维护性 0–4 分达到 3 分：每类缓存有 owner、上限、淘汰策略、失效条件和监控，无仅凭整体 RSS 猜测泄漏的盲区。

### Completion Evidence

部分完成，不能据此勾选完整 AC-3/AC-5：

- r94（设备 MD5 `a981f30e0d5e0b0a568d4e8f9f3f9e89`，SHA-256 `6d4161857686914e39fff12c3416f4ae57620870632c13e7653481d022f81c20`）于 2026-12-14 完成同进程 20 轮导航/播放页压力，run 为 `r3rust/out/qa-ux-20261214/runs/r94-stress20-final/`。
- `stress-memory.csv` 有完整 20 个样本；末 10 轮 RSS 为 17396–17584KB，极差 **188KB**（≤512KB）；线程 10–11，末 10 轮差 **0**（≤1）；无 panic、underrun、OOM，UX 导出 1609 行、`dropped_after_cap=0`。
- 该轨迹实际多次进入播放页（route 2 共 805 行、library 706 行、home 98 行），未可靠覆盖规格要求的“歌曲/专辑/搜索页面往返＋滚动”完整组合，因此只能证明本次负载下资源稳定，不能替代正式 20 轮功能压力。
- 早先 `r94-stress20` 与 `r94-stress20-valid` 因 BusyBox 不支持小数 `sleep` 及 `TouchTailMs` 会增加触摸前等待而超时，均保留为无效/中断轮，不得计入 20 轮。
- 独立 fresh-context 只读审查未发现阻断或重要正确性缺陷；建议后续处理 `R3_UXINPUT` 事件时钟换算，以及 CacheWriter 退出前 flush/join。本轮未为这两项重新构建候选。

---

## Task 7：全量回归、严格真机验收与未达标处置

**Status:** pending  
**Priority:** high  
**Maps AC:** AC-1、AC-2、AC-3、AC-4、AC-5  
**Depends:** Task 2、Task 3、Task 4、Task 5、Task 6

### 实施点

1. 运行既有 cover/JPEG 测试、输入与手势新测试、搜索结果等价测试、媒体播放控制测试；交叉编译最终单 bin，确认没有新增 lib target 链接问题。
2. 按 Task 1 冻结脚本做原始 baseline、当前候选和 `R3_UX_LEGACY=1` 对照；每场景至少 3 个有效交替轮，严格零掉帧每轮至少 300 个交互帧。无效轮保留并写明原因。
3. 用外部可见证据检查触控：输入事件轨迹、截图/帧序列，必要时以可用的高速摄像/录屏补充；没有外部采集时不得声称测得物理“手指到光子”延迟。
4. 若严格零掉帧失败：
   - 保留失败场景、长帧分布和最大任务；
   - 回到对应任务修复并重新构建，旧候选 run 不得冒充最终二进制；
   - 若证据证明受硬件/内核呈现机制限制，记录 blocked/fail 和精确阻塞点，向用户提交“继续架构级改造 / 接受响应预算 / 调整画质或分辨率”的选择，不自行降低标准。
5. 独立评审阶段另开 fresh context，检查并发、输入边界、缓存失效、统计口径、补丁范围和未达标声明。

### Test Requirements

- **rule**：AC-2 的所有指定场景逐轮满足零超时；AC-3 的对比、资源和无错误条件全部满足，或明确标记未通过及对应 AC。
- **rule**：最终二进制在设备上的 MD5/SHA‑256 与归档一致，源码构建后哈希未失配；`git diff --check` 通过，未运行 rustfmt 时如实说明。
- **rubric**：AC-4 达到每项 >=3、总分 >=18；独立评审对证据可信度评分 >=3/4。
- **rubric**：交付完整性 0–4 达到 4：绝对/相对数据、逐轮日志、无效轮、残余风险、未覆盖设备和物理延迟限制均清楚披露。

### Completion Evidence

未通过正式验收，AC-2/AC-3/AC-4 不得勾选：

- r88 内部脚本三轮绘制/内存 A/B：歌曲 draw median 6→4ms（-33.3%）、RSS peak 26364→17864KB（-32.2%）；专辑 draw median 13→7ms（-46.2%）、RSS peak 26308→17996KB（-31.6%）。结果分别见 `songs-r88-ac5.json`、`albums-r88-ac5.json`。这些不是最终 r94，也不是 evdev 触控延迟。
- r89 搜索内部脚本 draw median 6→4ms，但 P95 15.6→21ms（约 +34.6%），不满足 AC-3 的 P95 回退 ≤10%；见 `search-r89-ac5.json`。
- r89 歌曲 evdev 诊断窗 input→flip P95 31672µs、max 37926µs，>33ms/>50ms 均为 0，但严格 >16.129ms 仍有 834 个间隔；该轮 QA 曾超时，不能作为正常收尾的正式轮。
- r89 专辑 input→flip max 187194µs；r90 降到 44212µs，但仍有 >33ms=1、>50ms=1、max interval 72457µs。r91 tile 与 r93 label 缓存无收益并已回退；r93 专辑 max interval 97414µs，r93 搜索 >33ms=6、>50ms=5、input max 71118µs。
- r90 已消除 r89 定位到的约 96ms 同步 `build_groups` 长任务，但 r92 子阶段证据显示最坏专辑帧仍有 `album_art_us≈21–37ms`、`album_text_us≈29–30ms`，列表总绘制可达 55–66ms；长尾尚未解决。
- 截至 r94，未完成四场景各 3 个有效交替轮、每轮 ≥300 真实交互呈现帧的最终 A/B，因此没有完整 AC-2 结论；已有证据足以判定“严格零掉帧”和部分场景延迟门限未通过，不能宣称生产级满帧。
- 实测面板周期约 16.234ms/61.57Hz，与理论 16.129ms 存在差异。所有统计必须同时保留理论阈值、实际 jzfb 周期、flip 间隔及真正的 33/50ms 阻塞；不得把正常 16.234ms 间隔直接称为应用超时，也不得据此放宽或通过原严格阈值。
- AC-4 尚未由至少 3 段独立轨迹和真人按五项评分，不能由自动脚本或开发者主观判断替代。物理手指到光子延迟也没有外部高速摄像/光度计证据；现有 input→flip 仅为 evdev 最早事件到 flip 返回的设备内测量。

---

## Task 8：归档、设备恢复与最终报告

**Status:** pending  
**Priority:** medium  
**Maps AC:** AC-5  
**Depends:** Task 7（若 Task 7 blocked，则在用户要求停止时执行安全恢复）

### 实施点

1. 归档最终/最后候选二进制、hash、build log、本任务 tracked diff 和必要的独立补丁；与既有 audio/playback/font/pinyin、m4、JPEG 改动分文件/分来源说明。
2. 保存 spec、tasks、review、测试日志、逐轮 CSV/JSON、有效/无效 run 清单和开关回退说明。
3. 停止明确确认的本轮 PID，恢复五项配置到 `qa-original`，恢复正式路径；启动一次并验证唯一进程、exe、MD5、配置哈希和首页。
4. 最终报告分别列出：严格零掉帧是否通过、输入→pan 延迟、AC-5 相对收益、内存/线程、手感评分、未覆盖项和硬件限制。
5. 不 commit/push，不主动 maintain AOCI；若用户之后明确要求维护，再按当前 Guide 单独处理。

### Test Requirements

- **rule**：`restore-verification.json` 中五项配置均与各自 `qa-original` 匹配，正式播放器 MD5 为用户指定版本，单实例且界面正常。
- **rule**：证据 ZIP 通过完整性检查，SHA‑256 清单覆盖最终结果 JSON、二进制、补丁和原始指标。
- **rule**：最终报告不得把 blocked/fail 的 AC 写成通过，不得把 pan 提交间隔称为已测得的物理屏幕刷新完成时间。

### Completion Evidence

部分归档与恢复，正式交付未完成：

- 最后候选：`r3rust/out/qa-ux-20261213/binaries/r3player.r94`；MD5 `a981f30e0d5e0b0a568d4e8f9f3f9e89`，SHA-256 `6d4161857686914e39fff12c3416f4ae57620870632c13e7653481d022f81c20`。
- 完整工作区 `r3rust/player/src` diff 已归档到 `r3rust/out/qa-ux-20261214/r94-working-tree-full.patch`，SHA-256 `beb88734ea6a1c1f6f7f1c458a0abac09b2b7d7f67eab903586b241d83c9a328`。该补丁同时含用户既有 audio/playback/CUE/JPEG/pinyin 等改动，不是纯 UX 补丁。
- r94 真机单元测试 **45 passed; 0 failed**；独立 fresh-context Review 无阻断/重要发现，但尚未形成正式 AC 证据评分。
- `r94-touch-transition-smoke` 确认进入播放页、返回及 ALSA `audio: start rc=0`；没有独立 seek ack/播放位置连续前进断言，不能据此宣称 seek 与全部音频回归通过。
- 2026-12-14 已停止经 `/proc/<pid>/exe` 与 MD5 核验的 r94 QA 进程，并恢复五项配置到 `qa-original` 的指定 MD5：state `d1292429…`、ui `3d6e4eaf…`、library `c69ab32f…`、eq `3208c56a…`、home `b36c8f48…`。临时 UX/触摸 CSV 和测试二进制已清理。
- **正式播放器恢复未完成**：设备启动脚本使用 `/usr/data/r3dev/r3player`，没有明确的“用户指定正式版本”备份标识；停止 QA 后该路径仍为 r94，且未自行用其他未知二进制替换。最终没有启动并验证唯一正式实例，需用户确认正式版本后完成。
- 未 commit、未 push、未执行 `aoci_maintain`。AOCI 完整 Overview 已在压缩后重新加载且 Challenge 10/10 通过，但索引 dirty/stale，未声称治理对齐。

---

## 预期实施顺序与回滚边界

1. **只观测**：Task 1，可独立保留。
2. **低风险高收益**：Task 2 输入坐标/速度 → Task 3 手势/反馈。
3. **阻塞治理**：Task 4 保存/轮询/搜索；每项单独开关和对照。
4. **渲染与资源**：Task 5、Task 6；避免同时重写所有缓存，逐项用真机数据决定保留或回退。
5. **验收与恢复**：Task 7、Task 8。

任何切片若导致结果错误、封面错配、队列旧状态覆盖、明显内存增长或性能回退，立即关闭对应开关并保留失败证据，不把问题留给最终“统一优化”。
