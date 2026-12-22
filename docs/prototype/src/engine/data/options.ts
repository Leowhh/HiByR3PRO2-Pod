/**
 * data/options.ts
 * 由 legacy/index.html 拆分：原行 5475-5548
 */
import { note } from '@/engine/core/audio-engine';
import { screen } from '@/engine/core/dom';
import { leaf } from '@/engine/core/files';
import { recall } from '@/engine/core/persistence';
import { accents } from '@/engine/core/prefs-model';
import { library } from '@/engine/data/demo-library';
import { cfg } from '@/engine/state/store';
import { entries } from '@/engine/ui/guide';

// One catalogue drives the settings pages, type-ahead results and the web feature directory.
export const options={
 paper:['暮光湖','潮汐','跟随唱片','松影','我的照片'],glass:['彩色玻璃','透明玻璃','纯色'],
 statusBattery:['图标与百分比','仅图标','仅百分比','图标内数字'],night:['关闭','一直开启','日落后 · 19–7 时'],screenTime:['常亮','15 秒','30 秒','1 分钟','3 分钟','5 分钟'],
 crossfeed:['关闭','低','中','高'],gainMode:['低增益','高增益'],rg:['关闭','音轨','专辑'],
 resumeMode:['关闭','记住曲目','记住位置'],longMin:['关闭','5 分钟','10 分钟','20 分钟','30 分钟','60 分钟'],
 gap:['关闭','无缝播放','交叉淡化'],offTimeout:['关闭','5 分钟','10 分钟','15 分钟','20 分钟','30 分钟','45 分钟','1 小时'],
 lockLook:['简约','一览'],lockPaper:['主屏壁纸','专辑颜色','纯色','模糊封面'],
 wakeKeys:['仅电源键','任意按键'],holdStyle:['快捷菜单','收藏或加书签','均衡器','睡眠定时'],volStep:['1 级','2 级','5 级'],
 albumView:['网格','列表','唱片架'],nameRule:['歌曲歌手','专辑歌手'],yearOrder:['从新到旧','从旧到新'],flowStyle:['透视','平铺'],playlistsView:['列表','封面网格','唱片架'],seekStep:['10 秒','15 秒','30 秒','60 秒'],
 quickSlot:['睡眠定时','播放顺序','歌单','我喜欢','锁定屏幕','听歌统计','高解析度']
};
export const moreDefaults={
 statusBattery:0,statusHz:false,statusTime:true,screenTime:0,night:0,warm:53,offTimeout:0,lockLook:1,lockPaper:0,lockSlide:0,lockTime:true,lockKeys:false,wakeKeys:0,volStep:2,holdStyle:0,
 smartAwake:true,autoBT:true,smartWifi:false,
 gap:0,fadeSeconds:5,crossfeed:0,gainMode:0,rg:0,resumeMode:2,longMin:3,longPositions:{},marks:{},spokenSpeed:1.25,seekStep:2,
 albumSkip:false,folderSkip:false,albumView:0,nameRule:1,yearOrder:0,splitArt:false,splitGenre:false,flowStyle:0,flowGauge:true,flowLength:true,fastFlow:true,skipCopies:true,playlistsView:0,quickSlot:0,
 entityRatings:{},flowRating:false,listenTotal:0,listenDays:{},listenBySong:{},localModes:{},showDemo:true,
};

export const prefRoutes=['settings','general4','display','style','playPrefs','sound','controls','lockPrefs','connect','manage','connection','about','searchPrefs'];
export const acc=['#2088f4','#39b55a','#ff6952','#ff982d','#735ee3','#ec427b','#777d89','#089ba6','#36a3dc','#8758cc'];
export const field=(id,label,glyph,i=0,value='',hint='')=>({id,label,glyph,tone:acc[i],value,hint});
export let ownWall=recall('ownWall','');
export const setOwnWall=(v)=>{ownWall=v};
export const prefHooks=[];
export function prefTable(){
 const f=field;
 const choice=(k,label,hint='')=>({...f('prefPick:'+k,label,null,0,options[k][cfg[k]],hint),k});
 const flag=(k,label,hint='')=>({...f('prefFlag:'+k,label,null,0,'',hint),k,flag:true});
 const range=(k,label,glyph,min=0,max=100)=>({label,k,glyph,min,max,range:true});
 const block=(title,rows,note='')=>({title,rows,note});
 const leaf=(label,blocks,keywords='')=>({label,blocks,keywords});
 const table={
  settings:leaf('设置',[
   block('音乐',[
    {...f('playPrefs','播放设置','playTune',2,'','专业音频'),intro:true},
    f('manage','曲库与备份','library',3,'','音乐库 资料 文件夹 M3U')
   ]),
   block('设备',[
    f('connect','蓝牙与网络','bluetooth',0,cfg.linked||cfg.net&&cfg.wifi||'','无线连接'),
    f('display','外观与显示','appearance',5,'','亮度 界面'),
    f('controls','按键与转轮','wheel',7,'','手势 硬件键'),
    f('general4','通用','settings',6,'','关于 时间 电源')
   ])
  ]),
  playPrefs:leaf('播放设置',[]),sound:leaf('音效与声场',[]),
  manage:leaf('曲库与备份',[
   block('本地音乐',[f('import','导入文件','import',0,'','歌曲 歌词 CUE M3U 歌单'),f('scan4','更新音乐库','rotate',1,'','扫描 文件夹 添加目录'),f('local','本机曲目','storage',6,library.filter(t=>!t.demo).length+' 首'),...(library.some(t=>!t.demo)?[flag('showDemo','同时显示示例曲目')]:[])]),
   block('个人资料',[f('exportData','备份资料','save',3,'','导出 收藏 歌单 主屏'),f('importData','恢复资料','import',7,'','导入资料 旧版 TSV 评分')],'备份包含布局、歌单、收藏、评分、书签和预设。音频文件单独保留。')
  ]),
  connect:leaf('蓝牙与网络',[
   block('',[f('bt','蓝牙','bluetooth',0,cfg.bt?(cfg.linked||'未连接'):'关闭','耳机 蓝牙配对'),f('net','Wi-Fi','wifi',0,cfg.net?(cfg.wifi||'未连接'):'关闭','无线网络')],'连接状态仅在原型中演示。')
  ]),
  display:leaf('外观与显示',[
   block('',[f('style','壁纸与图标','home',7,options.paper[cfg.paper],'主屏 玻璃 照片'),f('lightPicker4','深浅模式','moon',4,cfg.autoLight4?'自动':cfg.light?'浅色':'深色','主题 夜间'),f('accent','强调色','brush',3,accents[cfg.accent]?.[0]),f('lockPrefs','锁定屏幕','lock',6,'','锁屏 背景')]),
   block('屏幕',[range('brightness','亮度','sun',10),choice('screenTime','自动熄屏'),flag('smartAwake','播放界面常亮')]),
   block('',[choice('night','暖色显示','夜间 护眼'),...(cfg.night?[range('warm','色温','sun')]:[])])
  ]),
  style:leaf('壁纸与图标',[
   block('',[f('wallFile','从照片中选择','photo',0),choice('glass','图标材质','透明 玻璃')])
  ]),
  lockPrefs:leaf('锁定屏幕',[
   block('',[choice('lockLook','播放控制','简约 一览'),choice('lockPaper','背景','壁纸 模糊封面')],'按电源键点亮屏幕，向上滑动解锁。')
  ]),
  controls:leaf('按键与转轮',[
   block('机身按键',[choice('holdStyle','长按播放键'),flag('guard','熄屏音量保护'),flag('lockKeys','锁屏时停用切歌和播放键')],cfg.guard?'熄屏时，连按两次音量键再调节。':''),
   block('iPod 模式',[f('startPod4',screen.classList.contains('podFront4')?'退出 iPod 模式':'进入 iPod 模式','wheel',0,'','转轮'),range('rimSense4','转轮灵敏度','wheel',20,120)],'转动选歌，中键进入，MENU 返回。播放中转动调音量，按中键后转动调进度。')
  ]),
  general4:leaf('通用',[])
 };
 for(const enrich of prefHooks)enrich(table,{f,choice,flag,range,block,leaf});
 return table
}

for(const [key,def] of Object.entries(moreDefaults))if(cfg[key]===undefined)cfg[key]=def;

