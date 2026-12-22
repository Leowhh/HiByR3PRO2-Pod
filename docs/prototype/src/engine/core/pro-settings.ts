/**
 * core/pro-settings.ts
 * 由 legacy/index.html 拆分：原行 10914-11201
 */
import { tap } from '@/engine/core/actions';
import { updateSound } from '@/engine/core/audio-engine';
import { endTransportFade } from '@/engine/core/audio-mix';
import { $, $$, constrain, esc, fmtHz, on, screen } from '@/engine/core/dom';
import { leaf } from '@/engine/core/files';
import { cancelBlend } from '@/engine/core/media-deck';
import { visibleMusic } from '@/engine/core/music-model';
import { modes, speedRate, toggle } from '@/engine/core/playback';
import { layoutNames, outputs, switchOutput } from '@/engine/core/prefs-model';
import { balanceLabel5 } from '@/engine/core/routing';
import { scan4 } from '@/engine/core/scan';
import { changePeer, usbDacActive, usbInDevice } from '@/engine/core/usb';
import { listeningName } from '@/engine/core/voicing';
import { icon } from '@/engine/data/icons';
import { options, prefHooks, prefRoutes } from '@/engine/data/options';
import { board, boardNote, boardRead, isPlan } from '@/engine/device/board';
import { btFormat4, endReceive4 } from '@/engine/device/wireless';
import { openLayer, paintRange } from '@/engine/overlays/layer';
import { tray } from '@/engine/overlays/quick';
import { sleepLabel } from '@/engine/screens/clock';
import { row } from '@/engine/screens/library';
import { cfg, current, state } from '@/engine/state/store';
import { addActions, ask4, button4, chip4, extendConfig, featurePage, panels4, persist4, popup4, register, tabs4 } from '@/engine/ui/extensions';
import { trail } from '@/engine/ui/guide';
import { cmd, playBtn, toast, volume } from '@/engine/ui/kit';
import { navigate } from '@/engine/ui/nav';
import { category, preferencesPage } from '@/engine/ui/prefs';
import { routes } from '@/engine/ui/render';
import { dbLabel } from '@/engine/ui/rows';
import { savePrefs } from '@/engine/core/save';

// HiBy R3 Pro II • playback settings. Physical outputs are a routing model only.
// The profile names of older builds remain stable for per-output EQ and volumes.
export const proDefaults=()=>({
  digitalLimit:85,bootVolume:30,bootFixed:false,bootPlay:false,fadeEdges:false,afterPick:0,
  abShow:false,speedShow:false,scanMode:0,nos:false,dacFilter:0,dsdMode:0,dsdCoax:0,dsdBoost:0,
  dualPo:0,dsdPlan:0,dsdReceiver:true,dsdRate:0,widthOn:false,widthAmount:20,voicingOn:false,voicingDepth:1,voicingValues:Array(10).fill(0),
  graphicOn:false,graphicVals:Array(10).fill(0)
});
// Preserve the previous shared cap for both outputs on the first migration.

export const proPages=new Set(['playPrefs','dac','dsd','sound','levels','playFlow','playUI']);
export const profNav=['settings','playPrefs'];

export const routeCodes=['PO','BAL','USB','蓝牙','S/PDIF','LO','LO'];
export const routeLabels=['3.5 mm · PO','4.4 mm · BAL','USB Audio','蓝牙','S/PDIF','3.5 mm · LO','4.4 mm · LO'];
export const routeGlyph=['phones','phones','usbPro','bluetooth','coaxPro','linePro','linePro'];
export const routeIndex=()=>outputs.indexOf(cfg.output);
export const portName=()=>routeLabels[routeIndex()]||'未连接';
export const routeCode=()=>routeCodes[routeIndex()]||'未连接';
export const isDigital=()=>['USB DAC','蓝牙','S/PDIF'].includes(cfg.output);
export const localDAC=()=>[0,1,5,6].includes(routeIndex());
export const headphones=()=>[0,1].includes(routeIndex());
export const volumeCap=()=>isDigital()?cfg.digitalLimit:cfg.limit;
export const lineActive=()=>routeIndex()===5||routeIndex()===6;
export const hasRemoteJack=()=>!lineActive()&&(routeIndex()===0||board.dual&&routeIndex()===1);
export const dsdPlans=['本机 DAC','USB Audio','S/PDIF','蓝牙'];
export const dsdIndex=()=>isPlan()?routeIndex():[0,2,4,3][cfg.dsdPlan]??0;
export const dsdChoiceKey=()=>dsdIndex()===4?'dsdCoax':'dsdMode';
export const dsdSelectable=()=>[2,4].includes(dsdIndex());
export const dsdChoice=()=>dsdSelectable()?options[dsdChoiceKey()][cfg[dsdChoiceKey()]]:dsdIndex()===3?'固定 PCM':dsdIndex()>=0?'本机自动':'未连接';
export const isDSD=t=>/^DS[DF]|^DSD|^DFF/i.test(t.format||'');
export const isMQA=t=>!!t.mqa||/MQ[AB]/i.test(t.format||'');
export const canShape=(t,limit)=>!isDSD(t)&&!isMQA(t)&&(!t.rate||t.rate<=limit);
export const mediaText=()=>[current().format, current().rate?fmtHz(current().rate):''].filter(Boolean).join(' · ');
export const dacLive=()=>localDAC()&&!isDSD(current());
export const eqCaption=()=>cfg.graphicOn?'十段':cfg.peqOn?'PEQ':cfg.eqOn?'五段':'关闭';
export function normalizePro(){
 if(!dsdPlans[cfg.dsdPlan])cfg.dsdPlan=0;
 if(!options.dsdCoax[cfg.dsdCoax])cfg.dsdCoax=1;
 for(const k of ['limit','digitalLimit'])cfg[k]=constrain(Math.round(Number(cfg[k])||85),10,100);
 cfg.bootVolume=constrain(Math.round(+cfg.bootVolume||0),0,cfg.limit);
 cfg.vol=constrain(Math.round(+cfg.vol||0),0,volumeCap());
 if(!Array.isArray(cfg.voicingValues)||cfg.voicingValues.length!==10)cfg.voicingValues=Array(10).fill(0);
 if(!Array.isArray(cfg.graphicVals)||cfg.graphicVals.length!==10)cfg.graphicVals=Array(10).fill(0);
 if(cfg.eqOn||cfg.peqOn)cfg.graphicOn=false
}

export function prefHeaderRight(k){
 if(['playPrefs','settings'].includes(k))return cmd('searchPrefs','搜索设置','search',22);
 if(k==='quickPrefs')return '<button class="tryPanel" data-act="quick" aria-label="试用控制中心">试用</button>';
 if(k==='usb')return cmd('usbHelp','USB 使用说明','info',21);
 if(k==='led')return usbInDevice()?cmd('usb','USB 工作模式','usbPro',21):playBtn('studioPlay');
 if(k==='levels')return cmd('explainPro:levels','音量与增益说明','info',21);
 if(['sound','playFlow','playUI'].includes(k))return playBtn('studioPlay');
 if(['dac','dsd'].includes(k))return cmd('explainPro:'+k,'关于'+(k==='dsd'?'DSD':'NOS'),'info',21);
 return ''
}
export function playCard(r,intro=false){
 const main=r.id==='dac';
 const start=main?portDrawing():intro?chip4('playTune',2):`<i class="proMark" style="--hue:${r.tone}">${icon(r.glyph,20,2)}</i>`;
 const line=intro?'音效与声场、输出与播放行为':r.desc;
 return `<button data-act="${r.id}" class="prefRow deskPro${main?' portCard':''}${intro?' introPro':''}">${start}<span><b>${esc(r.label)}</b><small>${esc(line)}</small></span>${icon('right',15,2.2)}</button>`
}
export function portDrawing(){
 const ix=routeIndex();
 if(!localDAC())return `<i class="portBadge">${icon(routeGlyph[ix]||'phones',24)}</i>`;
 return `<i class="portBadge portJack ${ix===1||ix===6?'balJack':''}" aria-hidden="true"><i></i></i>`
}
export function inactiveRow(r){
 return `<button class="prefRow bypassPro" data-waiting="${esc(r.id)}" aria-disabled="true" disabled><span>${esc(r.label)}</span><small>${esc(r.value)}</small></button>`
}
export function bypass(r,why){return {...r,inactive:true,value:why}}
export function proHero(id){
 if(id==='dsd')return dsdMonitor();
 if(id==='sound')return eqNotice();
 return ''
}
export function playOrderTitle(){return cfg.random?'随机播放':modes[cfg.loop]}
export function levelNote(){
 const t=current(),rg=cfg.rg===1?t.rgTrack:t.rgAlbum;
 return !cfg.rg?'回放增益读取文件标签，不改变音量刻度。':Number.isFinite(rg)?'当前'+options.rg[cfg.rg]+'补偿 '+dbLabel(rg)+' dB。':'当前曲目没有对应标签，保持原音量。'
}
export function dacNote(){
 if(!localDAC())return '当前输出不经过本机 DAC。切回 PO、BAL 或 LO 即可使用。';
 if(isDSD(current()))return '正在播放 DSD，PCM 滤波暂不生效。';
 return cfg.nos?'NOS 已接管 PCM 滤波。关闭后恢复「'+options.dacFilter[cfg.dacFilter]+'」。':'打开 NOS 会减少 PCM 插值处理，暂停下方滤波设置。'
}

export function outputChoices(){
 const names=['3.5 mm 耳机 · PO','4.4 mm 平衡 · BAL','USB Audio Out','蓝牙音频','S/PDIF 同轴','3.5 mm 线路 · LO','4.4 mm 线路 · LO'];
 return tray('输出选择 · 仅模拟',[
  ...[0,1,5,6,3,...(isPlan()?[2,4]:[])].map(i=>['switchOut:'+i,names[i],routeGlyph[i],routeIndex()===i]),
  ['dualJacks','同时插入两副耳机','phones',board.dual],
  ['detach','拔出耳机','close',routeIndex()<0]
 ])
}
export function hasActiveSource(){return board.receive||usbDacActive()}
export function removeJack(){
 if(state.playing)toggle();
 endReceive4(false);board.dual=false;
 switchOutput('未连接');persist4('已拔出 · 播放暂停')
}
export function chooseDual(){
 if(hasActiveSource())return toast('请先退出音频接收');
 board.dual=true;
 switchOutput(outputs[cfg.dualPo?0:1]);persist4('双插 · 优先 '+cfg.output)
}
export function selectPort(i,preserveDual=false){
 const out=outputs[i];if(!out||out===cfg.output&&!board.dual)return;
 if(hasActiveSource())return toast('请先退出音频接收');
 if(i===3)return tap('bt');
 if(i===2)return changePeer('decoder');
 if(i===4&&!isPlan())return toast('r140 仅支持同轴方案演示');
 const commit=()=>{
   if([5,6].includes(i)&&state.playing)toggle();
   if(!preserveDual)board.dual=false;
   switchOutput(out);persist4(portName()+' · 模拟')
 };
 if(i===5||i===6)return ask4('切到线路输出？','请先拔下 '+(i===6?'4.4':'3.5')+' mm 耳机，再连接外部功放。LO 为固定电平，网页不会提高音量。','切换到 LO',commit);
 commit()
}

export function dsdOutcome(rate=cfg.dsdRate){
 const ix=dsdIndex(),mode=cfg[dsdChoiceKey()];
 if(ix<0)return '等待连接';
 if([0,1,5,6].includes(ix))return '本机自动';
 if(ix===3)return 'PCM';
 if(ix===4)return mode!==0&&rate===0?'DoP · 2.8 MHz':'PCM · 88.2 kHz';
 if(mode===0)return 'PCM ≤ 384 kHz';
 if(mode===3)return cfg.dsdReceiver?'自动协商':'回退 PCM';
 if(!cfg.dsdReceiver)return '解码不支持';
 return options.dsdMode[mode]+' · '+['2.8','5.6','11.2'][rate]+' MHz'
}
export function dsdMonitor(){
 return `<div class="dsdPanel"><div><span>输出演示 · ${esc(isPlan()?routeCode():dsdPlans[cfg.dsdPlan])}</span><b>${esc(dsdOutcome())}</b></div>${tabs4('sourceDSD',options.dsdRate,cfg.dsdRate)}</div>`
}

export function explainPro(id){
 const [title,...body]={
  dac:['NOS 非过采样','R3 Pro II 使用两颗 CS43198。NOS 是芯片的非过采样模拟模式，会减少对 PCM 的数字插值处理。','开启后，快慢滚降和相位选择都暂时失效。高频响应会变，是否喜欢可以在真机上同音量比较。','网页只演示设置联动，不模拟 DAC 音色。'],
  dsd:['DSD 输出','PCM 会先转换格式。DoP 将 DSD 数据封装传输，Native 则直接传输。外接设备需要支持所选模式。','DSD 增益补偿用来缩小 DSD 与 PCM 之间的响度差。它与耳机高低增益、回放增益分别设置。','顶部三个测试音源只用于预览输出规则。网页不解码 DSD。'],
  levels:['音量与增益','耳机上限和开机音量用于 PO 和 BAL。数字上限用于蓝牙、USB Audio 和 S/PDIF。','耳机增益切换在网页中只记录档位。回放增益依据音轨或专辑标签补偿响度，音量刻度保持不变。'],
  eq:['采样率与音效','r140 图示均衡器适用于不高于 192 kHz 的音频，听感调校上限为 96 kHz。两者均跳过 DSD 和 MQA。','网页用示例曲或文件提供的采样率预览，无法验证真实 MQA 解码。']
 }[id]||['播放设置'];
 openLayer('proHelp',{title,body})
}
export function eqNotice(){
 const t=current();if(canShape(t,96000))return '';
 const what=canShape(t,192000)?'听感调校暂停':'听感调校、图示 EQ 暂停';
 return `<button class="proNotice" data-act="explainPro:eq">${icon('info',17)}${esc(mediaText())} · ${what}</button>`
}

export function proUnit(k,v){
 if(k==='dsdBoost')return dbLabel(v)+' dB';
 if(k==='widthAmount')return dbLabel(v)+'%';
 return v
}
export function proSlider(n,key,v){
 if(!['limit','digitalLimit','bootVolume','dsdBoost','widthAmount'].includes(key))return false;
 cfg[key]=v;
 if(key==='limit'||key==='digitalLimit'){
  if(cfg.vol>volumeCap())volume(volumeCap(),false,true);
  const knob=$('[data-slider="bootVolume"]',screen);
  cfg.bootVolume=Math.min(cfg.bootVolume,cfg.limit);
  if(knob){knob.max=cfg.limit;knob.value=cfg.bootVolume;paintRange(knob);$('[data-val="bootVolume"]',screen).textContent=cfg.bootVolume}
 }
 
 $$('[data-val="'+key+'"]',screen).forEach(b=>b.textContent=proUnit(key,v));
 savePrefs();return true
}

extendConfig({...proDefaults(),digitalLimit:cfg.limit,listeningPresets:[]});
for(const id of proPages){
 if(id==='playPrefs')continue;
 if(!prefRoutes.includes(id))prefRoutes.push(id);
 routes[id]=()=>preferencesPage(id);trail[id]=[...profNav]
}
Object.assign(trail,{scan4:[...profNav],dsd:[...profNav,'dac'],eqBank4:[...profNav,'sound','studio']});
for(const id of ['studio','eq','myEQ','voicing','spatial','channel4','graphic'])trail[id]=[...profNav,'sound'];
Object.assign(options,{
 scanMode:['手动','自动'],afterPick:['进入播放页','留在曲库','进入播放队列'],
 dacFilter:['快速 · 低延迟','慢速 · 低延迟','快速 · 相位补偿','慢速 · 相位补偿'],
 dualPo:['4.4 mm','3.5 mm'],dsdMode:['PCM','DoP','Native','自动'],dsdCoax:['PCM','DoP'],dsdRate:['DSD64','DSD128','DSD256'],
 voicingDepth:['细调','标准','宽幅']
});
normalizePro();
on('reset4',()=>{Object.assign(cfg,proDefaults());state.segment=null;state.restartMusic=false;endTransportFade()});
prefHooks.push((t,{f,flag,range,block,leaf,choice})=>{
 const row=(id,name,ic,i,desc,hint='')=>({...f(id,name,ic,i,'',hint),hub:true,desc});
 const d=dsdChoiceKey(),isBT=dsdIndex()===3;
 const outputRow=f('output','输出选择',routeGlyph[routeIndex()]||'phones',4,portName(),'单端 平衡 线路输出 耳机 PO LO BAL USB Audio 蓝牙 S/PDIF');
 t.playPrefs=leaf('播放设置',[
  block('',[row('dac','输出与解码','phones',3,portName()+' · '+(dacLive()?(cfg.nos?'NOS 已开':'DSD、NOS'):'DSD 输出'),'DAC')]),
  block('',[
   row('sound','音效与声场','wavePro',5,'听感调校、均衡器与声道平衡'),
   row('levels','音量与增益','gainPro',3,(headphones()?options.gainMode[cfg.gainMode]+' · ':'')+(isDigital()?'数字':'本地')+'上限 '+volumeCap()+' · 回放增益'),
   row('playFlow','播放与衔接','timingPro',0,playOrderTitle()+' · '+(cfg.gap?options.gap[cfg.gap]:'续播与曲间过渡')),
   row('playUI','播放界面','panelPro',1,'布局、复读、倍速与点歌行为'),
   {...row('scan4','歌曲扫描','rotate',7,(cfg.scanMode?'自动':'手动')+'扫描 · '+visibleMusic().length+' 首音乐','扫描音乐模式 TF 卡'),skipSearch:true}
  ])
 ]);
 t.dac=leaf('输出与解码',[
  block('输出 · 模拟',[outputRow,
    ...(localDAC()?[
      { ...f('jackMode','输出模式','linePro',4,lineActive()?'LO · 线路':'PO · 耳机','耳机 线路输出 LO PO') },
      ...(board.dual?[choice('dualPo','双插优先','双插 插孔')]:[])
    ]:cfg.output==='蓝牙'?[f('bt','蓝牙耳机','bluetooth',4,cfg.linked||'未配对'),f('bt','音频编码','hiRes',6,btFormat4())]:[]),
    f('dsd','DSD 输出模式','hiRes',7,isPlan()?dsdChoice():'方案演示','补偿 数字输出 DoP Native')],
    lineActive()?'LO 固定电平，拔插后恢复 PO。网页不会提高音量。':cfg.output==='蓝牙'?'双声道 PCM。断开蓝牙将暂停播放，恢复本机输出。':'拔出正在使用的耳机时自动暂停。'),
  block('本机 DAC · 双 CS43198',[dacLive()?flag('nos','NOS 非过采样','无过采样 非超采样 Non Oversampling'):bypass(flag('nos','NOS 非过采样'),cfg.nos?'已存 · 开':'已存 · 关'),
   dacLive()&&!cfg.nos?choice('dacFilter','数字滤波器','慢速 快速 滚降 相位 低延迟'):bypass(choice('dacFilter','数字滤波器'),dacLive()?'NOS 已接管':'暂不适用')
   ,f('dacRead','芯片状态','info',6,'查看','DRE 双 DAC 寄存器')
  ],dacNote()),
 ]);
 t.dsd=leaf('DSD 输出',[
  block('',[isPlan()?{...outputRow,skipSearch:true}:f('planDsd','输出选择',routeGlyph[dsdIndex()],4,dsdPlans[cfg.dsdPlan]),dsdSelectable()?choice(d,'DSD 输出模式','DSD PCM DoP Native'):bypass({...choice(d,'DSD 输出模式'),skipSearch:true},dsdChoice()),
   range('dsdBoost','DSD 增益补偿','speaker',0,6)
  ],!isPlan()?'仅保存方案，当前播放输出不变。r140 暂不扫描 DSF 和 DFF。':isBT?'蓝牙输出固定转换为 PCM。':!dsdSelectable()?'本地接口自动处理。切换到 USB Audio 或 S/PDIF 可选模式。':dsdIndex()===4?'选择 DoP 时，仅 DSD64 走 DoP。其余转换为 88.2 kHz PCM。':'USB Audio 最高可选 DSD256。外接解码器需要支持所选格式。'),
  ...(dsdIndex()===2&&cfg.dsdMode!==0?[block('',[flag('dsdReceiver','接收端支持所选模式')])]:[]),
  block('',[],'网页不解码 DSD。')
 ]);
 t.sound=leaf('音效与声场',[
  block('',[
   f('voicing','听感调校','wavePro',5,cfg.voicingOn?(canShape(current(),96000)?listeningName():'暂停'):'关闭','音色 温度 冷暖 低频 人声 齿音 女声 下潜 动态 瞬态 起音 空气感'),
   f('eqOpen4','均衡器','sliders',3,eqCaption(),'EQ PEQ 图示 十段 五段 参数均衡 音效 预设 APO'),
   flag('perOutput','按输出记忆音效','按耳机保存 听感调校 EQ 声场')
  ]),
  block('',[
   f('spatial','声场','fieldPro',0,cfg.widthOn?dbLabel(cfg.widthAmount)+'%':'关闭','声场插件 音场 宽度'),
   f('channel4','声道平衡','phones',7,cfg.mono?'单声道':cfg.swap4?'左右互换':balanceLabel5(cfg.matchLevel4),'声道校准 左右平衡 声道补偿 单声道 互换'),
   choice('crossfeed','声道交混','Crossfeed')
  ],cfg.perOutput?'切换输出时，分别记住听感、EQ 和声场。':'所有输出共用当前听感、EQ 和声场。')
 ]);
 t.levels=leaf('音量与增益',[
  block('',[headphones()?choice('gainMode','耳机增益','增益设置 高增益 低增益'):bypass(choice('gainMode','耳机增益'),'仅 PO / BAL'),choice('rg','回放增益','ReplayGain 响度补偿 音轨 专辑')],cfg.rg?levelNote():''),
  block('音量上限',[{...range('limit','耳机最大音量','phones',10,100),hint:'最大音量限制 音量上限 本地输出'},{...range('digitalLimit','最大数字音量','usbPro',10,100),hint:'最大数字音量输出 音量上限'}]),
  block('',[flag('bootFixed','指定开机音量','开机默认音量'),...(cfg.bootFixed?[range('bootVolume','开机默认音量','speaker',0,cfg.limit)]:[])],cfg.bootFixed?'仅用于 PO 和 BAL。':'开机沿用上次的耳机音量。')
 ]);
 t.playFlow=leaf('播放与衔接',[
  block('',[f('mode','播放模式','shuffle',0,playOrderTitle(),'播放顺序 列表播放 单曲循环 列表循环 随机播放'),choice('resumeMode','断电记忆播放','开机续播 断点 位置 曲目'),...(cfg.resumeMode?[flag('bootPlay','开机自动续播')]:[])],cfg.bootPlay&&cfg.resumeMode?'播放中关机，下次开机自动继续。':''),
  block('',[choice('gap','无缝与交叉淡化','曲间过渡 无缝播放 交叉淡化 Crossfade Gapless'),...(cfg.gap===2?[range('fadeSeconds','淡化时长','swipe',1,15)]:[]),flag('fadeEdges','播放和暂停时淡入淡出','开始 停止')],isPlan()?'网页以可解码曲目预演曲间过渡。':'r140 仅保存曲间过渡设置。'),
  block('',[flag('folderSkip','文件夹跳曲','跨文件夹 目录'),flag('albumSkip','专辑跳曲','跨专辑')],'从文件夹或专辑播放时，播完最后一首会进入下一组。单曲循环时暂停自动跳曲。')
 ]);
 t.playUI=leaf('播放界面',[
  block('',[f('layout','播放页布局','player',5,layoutNames[cfg.layout]||layoutNames[0],'标准 沉浸 封面'),choice('afterPick','点歌后','自动滑到播放列表 自动进入队列')]),
  block('播放页快捷键',[flag('abShow','A–B 复读','AB 循环 复读功能 片段'),flag('speedShow','倍速播放','速度快捷键')],'开启后可在播放页直接设置起止点和速度。'),
  block('',[f('speed','播放速度','speed',3,speedRate()+'×','倍速'),f('sleep','睡眠定时','moon',4,sleepLabel(),'倒计时 定时关机 睡眠关机')])
 ]);
 t.scan4=leaf('歌曲扫描',[block('',[choice('scanMode','扫描音乐模式','自动扫描 手动扫描 TF 卡 USB')])])
});
addActions({
 dualJacks:chooseDual,
 jackMode:()=>popup4('输出模式',[[0,'PO · 耳机'],[5,'LO · 线路']].map(([n,s])=>['jackPick:'+n,s,n?'linePro':'phones',!!n===lineActive()])),
 jackPick:v=>{
  const bal=[1,6].includes(routeIndex()),both=board.dual;
  if(!!+v===lineActive())return;
  selectPort(+v+(bal?1:0),both)
 },
 planDsd:()=>popup4('输出方案 · 仅演示',dsdPlans.map((name,i)=>['dsdPlan:'+i,name,routeGlyph[[0,2,4,3][i]],cfg.dsdPlan===i])),
 dsdPlan:i=>{if(!isPlan()&&dsdPlans[+i]){cfg.dsdPlan=+i;persist4()}}
});
on('option',(k,v)=>{if(k==='dualPo'&&board.dual&&localDAC())switchOutput(outputs[v?0:1])});
on('afterRoute',()=>{if(!localDAC())board.dual=false});
routes.dacRead=()=>featurePage('芯片状态',
 boardNote('双 CS43198',localDAC()?'网页只展示配置。两颗芯片都回读一致，才可在真机确认生效。':'当前未使用本机 DAC。','hiRes')+
 category('本机 PCM',boardRead('当前接口',portName())+boardRead('滤波设置',cfg.nos?'NOS':options.dacFilter[cfg.dacFilter])+
 boardRead('左声道 DAC','无实时读数')+boardRead('右声道 DAC','无实时读数'))+
 category('r140 初始值',boardRead('DRE_EN','0 · 待验证')+boardRead('DOP_EN','0 · 未启用'),
 '沿用软件淡入淡出、衰减和切换保护。硬件静音接口未生效。'));
register('sourceDSD',i=>{if(options.dsdRate[+i]){cfg.dsdRate=+i;persist4()}});
panels4.set('proHelp',({title,body})=>`<div class="veil" data-act="close"></div><div class="tray question4 proInfo" role="dialog" aria-label="${esc(title)}" data-touch="tray"><h3>${esc(title)}</h3>${body.map(p=>`<p>${esc(p)}</p>`).join('')}${button4('close','知道了','','solid')}</div>`);
addActions({explainPro,switchOut:i=>selectPort(+i)});
on('action',(k,arg)=>{
 if(k==='prefOpt'&&arg==='gainMode,1'&&!cfg.gainMode){
  if(headphones())ask4('切换到高增益？','适用于较难驱动的耳机。先降低聆听音量，再确认切换。网页只记录档位。','高增益',()=>{cfg.gainMode=1;persist4('高增益 · 模拟')});
  return true
 }
 if(k==='prefFlag'&&arg==='nos'&&!dacLive())return true;
 if(k==='prefPick'&&(arg==='dacFilter'&&(!dacLive()||cfg.nos)||['dsdMode','dsdCoax'].includes(arg)&&!dsdSelectable()))return true;
 if(k==='prefOpt'&&arg.startsWith('dacFilter,')&&(!dacLive()||cfg.nos))return true;
 if(k==='prefOpt'&&/^dsd(Mode|Coax),/.test(arg)&&(!dsdSelectable()||!arg.startsWith(dsdChoiceKey()+',')))return true;
 if(k==='prefHit'&&arg.startsWith('scan4|')){navigate('scan4');return true}
});
on('option',(k,v)=>{
 if(['folderSkip','albumSkip','abShow'].includes(k))cancelBlend();
 if(k==='abShow'&&!v)state.segment=null;
 if(k==='resumeMode'&&!v)cfg.bootPlay=false;
 if(k==='dacFilter')toast('滤波器已保存 · 模拟',null,950);
 if(k==='voicingOn'){state.beforeTune=false;updateSound()}
 if(['widthOn','voicingDepth'].includes(k))updateSound();
 if(k==='mono')updateSound();
});

