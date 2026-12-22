/**
 * ui/help-content.ts
 * 由 legacy/index.html 拆分：原行 10100-10202
 */
import { tap } from '@/engine/core/actions';
import { isSpoken, statsPage } from '@/engine/core/music-model';
import { newQueue, setTrack } from '@/engine/core/playback';
import { askShut4 } from '@/engine/core/power';
import { scan4 } from '@/engine/core/scan';
import { blankDemo, demoQueue } from '@/engine/data/demo-library';
import { spokenExamples } from '@/engine/screens/spoken';
import { cfg, current } from '@/engine/state/store';
import { extraDemos } from '@/engine/ui/extensions';
import { entries, launchDemo, trail } from '@/engine/ui/guide';
import { openSwitcher } from '@/engine/ui/app-switcher';
import { navigate, openDirect } from '@/engine/ui/nav';
import { paint } from '@/engine/ui/render';

// The desktop guide sits outside the hardware screen. It never injects extra menu items.

Object.assign(trail,{
 bt:['settings','connect'],wifiPlus:['settings','connect'],style:['settings','display'],
 ratings:['library'],statsPage:['library'],era4:['library'],scan4:['settings','manage'],
 searchPrefs:['settings'],lyricsFind4:['now','info'],eqBank4:['settings','sound','studio']
});
// 仅显式演示装入四个真实页面，正常启动不虚构后台记录。
extraDemos.set('switcher',()=>{
 for(const id of ['clock','settings','fileManager','library'])openDirect(id);
 openSwitcher()
});
extraDemos.set('coverDemo',()=>{
 openDirect('now');
 newQueue(cfg.showDemo?demoQueue:[blankDemo.id],'示例音乐',blankDemo.id);
 setTrack(blankDemo.id,false);paint()
});
extraDemos.set('song5',()=>{openDirect('now');tap(isSpoken(current())?'chapterMenu':'trackmenu')});
extraDemos.set('mode5',()=>{openDirect('now');tap('mode')});
extraDemos.set('browse5',()=>{launchDemo('library');tap('browse5')});
extraDemos.set('editLists5',()=>{launchDemo('collections');tap('listOptions5')});
extraDemos.set('order5',()=>{launchDemo('library');tap('sort')});
extraDemos.set('queueTools5',()=>{openDirect('queue');tap('sortQueue')});
extraDemos.set('tools5',()=>{openDirect('now');if(!isSpoken(current()))tap('tools')});
extraDemos.set('power5',()=>{openDirect('home');askShut4()});
extraDemos.set('voice5',()=>{
 if(!isSpoken(current())){const t=spokenExamples[0];newQueue([t.id],t.album,t.id);setTrack(t.id,false)}
 openDirect('audiobook');navigate('now')
});
entries.splice(0,entries.length,
 ['主屏与操作',[
  ['switcher','最近应用','演示四张后台卡片。左右浏览，上划关闭，轻点打开。','tiles','后台 多任务 手势 堆叠'],
  ['startupDark','启动页 · 深色','轻触屏幕结束预览。','moon','Lyra OS 开机 启动画面'],
  ['startupLight','启动页 · 浅色','轻触屏幕结束预览。','sun','Lyra OS 开机 启动画面'],
  ['editHome','编辑主屏','长按主屏，拖动图标、交换位置或移除。','grid4'],
  ['addWidget','添加小组件','选择大小，再点主屏上要放的位置。','plus'],
  ['addShortcut','添加快捷方式','把歌单、我喜欢或均衡器放在手边。','home'],
  ['apps','全部应用','主屏中间上滑，打开应用或把它添加到主屏。','tiles'],
  ['fileManager','文件管理','浏览 TF 卡和 OTG U 盘，查找、试听或跨盘整理文件。','folder','TF 卡 U 盘 OTG 复制 目录 重命名 移动 封面 歌词'],
  ['mainQuick','控制中心','从顶部下拉。点按开关，长按进入连接列表。','sliders'],
  ['ipod4','iPod 模式','转动选歌，中键进入，MENU 返回。','wheel','虚拟转轮'],
  ['ipodPlay4','用转轮定位','转动调音量，按中键后转动调进度。','player']
 ]],
 ['音乐',[
  ['library','歌曲','按字母定位，左滑插播，长按打开菜单。','musicSolid'],
  ['search','搜索音乐','九键输入数字或拼音首字母，也可切换拼音和全键盘。','search','九键 9键 拼音 英文 数字 键盘 输入法'],
  ['albums','专辑','网格和列表共用同一批专辑。','disc'],
  ['flow','唱片架','左右滑动或点两侧封面切换，点中央封面看曲目。点骰子随机抽三张。','vinyls'],
  ['artists','歌手','选一位歌手，浏览专辑与曲目。','artist'],
  ['folders','文件夹','按实际目录浏览，长按整组加入队列。','folder'],
  ['collections','歌单与播放记录','新建歌单，查看最近播放、常听和最近添加。','libraryStack','批量管理 导入 M3U'],
  ['favorites','我喜欢','点爱心收藏，再点取消。','heartOn'],
  ['browse5','分类与排序','按流派、年代、作曲家、格式或音质浏览。','sort','高解析度 Hi-Res'],
  ['ratings','我的评分','分别查看歌曲、专辑与歌手的星级。','star'],
  ['statsPage','听歌统计','最近七天和累计收听时长。','low']
 ]],
 ['播放与听书',[
  ['now','正在播放','左右换歌，点封面展开控制，长按全屏。','player','波形 拖动'],
  ['coverDemo','默认封面','打开没有封面的示例曲《落日回声》。','photo','无封面 缺省 缺图'],
  ['song5','歌曲选项','播放页右上角的常用操作。','more','倍速 加入歌单 评分'],
  ['mode5','播放顺序','顺序、列表循环、单曲循环或随机。','shuffle'],
  ['lyrics','歌词','上滑打开，长按一句从这里听。','lyrics','偏移 全屏'],
  ['info','歌曲信息','音频参数、标签、位置与所属专辑。','info'],
  ['lyricsFind4','封面与歌词','选择本地封面与歌词，导出已有歌词。','photo','LRC TXT'],
  ['queue','播放队列','插播、排序、移除或存为歌单。','queue'],
  ['audiobook','听书','把本地有声书或播客加入书架。','books'],
  ['voice5','听书播放','独立倍速、快进回退、加书签和定时。','bookmark'],
  ['chapters4','章节目录','跳到文件内的章节或 CUE 分轨。','library'],
  ['sleep','睡眠定时','按时长或当前曲目结束时停止。','moon'],
  ['clock','时钟','切换表盘，调整日期和时间。','clock']
 ]],
 ['声音',[
  ['dac','输出与解码','切换耳机与数字输出，比较 NOS 和数字滤波。','phones','数字滤波器 PO LO BAL'],
  ['dsd','DSD 输出','模拟不同格式、输出路径和解码能力的组合。','hiRes','DoP Native PCM 增益补偿'],
  ['sound','音效与声场','调整音色、均衡、声场与左右平衡。','sliders','听感调校 EQ PEQ'],
  ['voicing','听感调校','对比同一段音乐，调整十项听感并保存预设。','curve','音色 低频 人声 齿音 预设 瞬态 动态'],
  ['graphic','十段均衡','拖动频段，切换预设，查看响应曲线。','sliders','EQ 31 Hz'],
  ['spatial','声场','调整立体声宽度，比较原声。','phones','音场'],
  ['levels','音量与增益','高低增益、回放增益、开机音量与两路上限。','speaker','ReplayGain'],
  ['eq','五段均衡','六组预设，可逐段调整增益。','sliders','EQ'],
  ['studio','参数均衡','调整频率、增益和 Q 值，试听后应用。','curve','PEQ APO'],
  ['channel4','声道平衡','单声道、互换左右声道、细调补偿。','speaker']
 ]],
 ['设置与本地资料',[
  ['settings','设置','按音乐和设备分组，右上角可搜索。','settings'],
  ['playPrefs','播放设置','R3 Pro II 的播放、调音、输出与扫描设置。','playTune','专业音频'],
  ['playFlow','播放与衔接','播放顺序、续播、跨目录和曲间衔接。','shuffle','断电记忆 无缝 交叉淡化'],
  ['playUI','播放界面','选择布局、A–B 复读、倍速和点歌后的去向。','player','播放列表'], 
  ['manage','曲库与备份','导入音频，备份与恢复个人资料。','import'],
  ['scan4','更新音乐库','选择目录，扫描新增文件或重新读取。','rotate'],
  ['local','本机曲目','查看本次导入的音乐，重新关联本地文件。','storage'],
  ['connect','蓝牙与网络','模拟选网、配对与自动重连。','bluetooth','Wi-Fi'],
  ['display','外观与显示','控制中心、字号、亮度、配色与锁屏。','appearance'],
  ['saver','屏保','熄屏前短暂展示专辑或自选照片。','photo','屏幕保护 专辑封面 动态封面'],
  ['style','壁纸与图标','在自己的主屏布局上预览壁纸和玻璃。','photo'],
  ['lockView','锁屏预览','按电源键点亮后向上滑动解锁。','lock'],
  ['controls','按键与转轮','长按播放键的动作、音量保护、转轮灵敏度。','finger'],
  ['general4','通用','USB、指示灯、电池、日期与关于本机。','settings'],
  ['usb','USB 工作模式','检查连接角色，预演样卡导出和 USB 音频输入。','usbPro','USB DAC feedback U 盘 存储 充电 手机'],
  ['led','LED 指示灯','查看电源键灯色，按格式试亮，夜间可关闭。','lampIO','PCM DSD MQA MQB 采样率 呼吸灯'],
  ['batteryUsage','电量统计','查看 8 天模拟耗电、充电记录和熄屏播放时长。','battery','用量 分时 统计 电池'],
  ['battery','电池与关机','电量百分比、省电关机与一次性睡眠定时。','battery','电源'],
  ['quickPrefs','控制中心','在外观与显示里替换或拖动五个快捷按钮。','panelPro','快捷菜单'],
  ['about','关于本机','查看 DAC 芯片、CPU 型号和屏幕参数。','info','君正 X1600E CS43198']
 ]]);


// 完成目录注册后再收集直达页，避免初始化时只读到空目录。
export const tryPages5=new Set(['home','addApp','bt','wifiPlus','artView','clockZones','era4','power5','eqBank4','lockPrefs','order5','queueTools5','editLists5','tools5','searchPrefs',...entries.flatMap(g=>g[1].map(e=>e[0]))]);
