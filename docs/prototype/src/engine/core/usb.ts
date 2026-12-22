/**
 * core/usb.ts
 * 由 legacy/index.html 拆分：原行 11706-11967
 */
import { signalUse } from '@/engine/core/device-tick';
import { $, fire, fmtHz, on } from '@/engine/core/dom';
import { importing, leaf } from '@/engine/core/files';
import { toggle } from '@/engine/core/playback';
import { outputs, switchOutput } from '@/engine/core/prefs-model';
import { scan4, updateLibrary4 } from '@/engine/core/scan';
import { icon } from '@/engine/data/icons';
import { prefHooks } from '@/engine/data/options';
import { wakeBoard } from '@/engine/device/aux-pages';
import { board, boardNote, boardRead, chooseDisk, diskExamples, diskPartitions, isPlan, refreshCards, simName, switchPlan, tfHere, tfTitle, tfWritable } from '@/engine/device/board';
import { fileBox } from '@/engine/device/files';
import { boardUpdating } from '@/engine/device/recovery';
import { endReceive4 } from '@/engine/device/wireless';
import { openLayer } from '@/engine/overlays/layer';
import { tray } from '@/engine/overlays/quick';
import { cfg, scene, state, view } from '@/engine/state/store';
import { addActions, ask4, button4, chip4, extendConfig, featurePage, hint4, line4, panels4, persist4, popup4, section4 } from '@/engine/ui/extensions';
import { entries, trail } from '@/engine/ui/guide';
import { toast } from '@/engine/ui/kit';
import { closeOverlay } from '@/engine/ui/nav';
import { category } from '@/engine/ui/prefs';
import { paint, routes } from '@/engine/ui/render';
import { tabs4 } from '@/engine/ui/extensions';
import { savePrefs } from '@/engine/core/save';

// Saved policy and observed Type-C roles are separate. Only the explicit
// rehearsal can take the card offline or reserve local audio for UAC2.
export const usbDefaults={usbRole:0,usbUse:0,usbDacPower:false,usbFeedback:false,usbReturn:'3.5 mm'};

export const usbRoles=['自动','设备','OTG'],usbUses=['文件传输','USB DAC'];
export const usbPeers={
 computer:['电脑','computerIO',1],phone:['手机','phoneIO',1],
 disk:['U 盘','storage',2],decoder:['外接解码器','usbPro',2],charger:['充电器','powerIO',0]
};
export const usbInputRates=[0,44100,48000,96000,192000,384000];

export const usbInDevice=()=>usbPeers[state.usbPeer]?.[2]===1;
export const usbDacActive=()=>isPlan()&&usbInDevice()&&usbFits(state.usbPeer)&&cfg.usbUse===1&&!board.failure;
export const usbStorage=()=>isPlan()&&usbInDevice()&&board.exported;
export const usbPowered=()=>state.usbPeer==='charger'||usbInDevice();
export const usbCharging=()=>usbPowered()&&!board.powerIssue&&!board.chargeHold&&(!usbDacActive()||cfg.usbDacPower)&&cfg.battery4<100;
export const usbChargeText=()=>!usbPowered()?'电池供电':board.powerIssue?'充电中断':board.chargeHold?'保护保持':
 usbCharging()?'充电中':usbDacActive()&&!cfg.usbDacPower?'仅供电':'已充满';
export const usbLiveRole=()=>usbPeers[state.usbPeer]?.[2]||0;
export const peerName=()=>usbPeers[state.usbPeer]?.[0]||'未连接';
export const usbFits=(id,role=cfg.usbRole)=>!role||!usbPeers[id]?.[2]||role===usbPeers[id][2];
export const adbLabel=()=>usbLiveRole()===2?'主机态不可用':!usbInDevice()?'未连接':usbDacActive()||usbStorage()?'共存待验证':'ADB 调试';
export const usbFunction=()=>usbStorage()?'TF 卡只读导出':usbDacActive()?'USB DAC 输入':usbInDevice()?'ADB 调试':
 state.usbPeer==='disk'?(diskPartitions().length?'外部存储':'未识别挂载点'):state.usbPeer==='decoder'?(cfg.output==='USB DAC'?'USB 音频输出':'音频输出未接通'):
 state.usbPeer?'仅供电':'未连接';
export function usbActivity(){
 if(usbInDevice())return usbFunction()+' · '+usbChargeText();
 if(state.usbPeer==='disk')return 'OTG · '+(diskPartitions().length?diskPartitions().length+' 个分区':'挂载点未识别');
 if(state.usbPeer==='decoder')return cfg.output==='USB DAC'?'OTG · USB Audio Out':'OTG · 未接通音频';
 return state.usbPeer?usbChargeText():'模拟接入设备'
}
export function releaseExport(){
 if(!board.exported)return;
 board.exported=false;refreshCards()
}
export function setUsbPeer(id){
 const old=state.usbPeer;
 if(id===old)return;
 const wasExport=board.exported;
 state.usbPeer=id;state.usbRate=0;
 board.failure='';board.chargeHold=false;board.powerIssue=false;
 if(id&&board.sleep)wakeBoard();
 if(wasExport)releaseExport();
 fire('usbPeerChanged',old,id);
 if(usbDacActive()){
  if(state.playing)toggle();
  endReceive4(false)
 }
 signalUse();
 if(cfg.scanMode===1&&(id==='disk'||old==='disk')&&tfHere())scanOnUsbChange()
}
export function scanOnUsbChange(){
 if(!scan4.job&&!importing&&!usbStorage())updateLibrary4()
}
export function pauseForUsb(){
 if(!usbStorage()&&!usbDacActive()&&!board.receive&&!board.sleep)return false;
 toast(board.sleep?'请先唤醒播放器':board.receive?'请先退出蓝牙接收':usbStorage()?'导出中，请先安全弹出 TF 卡':'USB DAC 已接管，请先断开 USB');
 return true
}

export function loseUsb(){
 const wasDisk=state.usbPeer==='disk',wasExport=usbStorage(),playing=fileBox.diskPlaying();
 if(state.overlay)closeOverlay();
 if(cfg.output==='USB DAC')switchOutput(cfg.usbReturn);else setUsbPeer('');
 if(wasExport){board.card='observed';refreshCards()}
 persist4(wasExport?'意外断开，TF 卡只读重挂':wasDisk?(playing?'U 盘已移除，播放已停止':'U 盘已移除'):'USB 已断开')
}
export function changePeer(id,openDisk=false){
 if(id&&!Object.hasOwn(usbPeers,id))return;
 if(id&&boardUpdating())return toast('请先结束更新预演');
 if(id==='decoder'&&board.receive)return toast('请先退出蓝牙接收');
 if(id===state.usbPeer)return;
 const mismatch=isPlan()&&!usbFits(id),storage=usbStorage(),prior=state.usbPeer;
 const commit=()=>{
   if(mismatch)cfg.usbRole=0;
   if(id==='disk'&&openDisk)scene().openDisk=true;
   if(cfg.output==='USB DAC')switchOutput(cfg.usbReturn);
   if(id==='decoder'&&isPlan())switchOutput('USB DAC');else setUsbPeer(id);
   persist4(view()==='usb'||view()==='usbStatus'?'':id?peerName()+' · '+usbActivity():'USB 已断开')
 };
 if(mismatch||storage||prior&&id||fileBox.diskPlaying()){
   const title=mismatch?'改用自动识别？':storage?'已安全弹出？':!id?'弹出 U 盘？':'切换 USB 连接？';
   const notes=[];
   if(storage)notes.push('请先在'+peerName()+'上弹出 TF 卡，确认后将重新挂载。');
   if(fileBox.diskPlaying())notes.push('正在播放 U 盘中的音乐，弹出后会停止。');
   if(mismatch)notes.push(usbPeers[id][0]+'需要「'+usbRoles[usbPeers[id][2]]+'」模式。切回自动即可识别。');
   else if(id&&prior)notes.push('将断开'+peerName()+'，接入'+usbPeers[id][0]+'。');
   return ask4(title,notes.join(''),mismatch?'改为自动':id?'切换':storage?'已弹出':'弹出',commit)
 }
 commit()
}
export function setUsbRole(i){
 if(!usbRoles[i]||cfg.usbRole===i)return;
 const save=()=>{
   if(isPlan()&&!usbFits(state.usbPeer,i)){
     if(cfg.output==='USB DAC')switchOutput(cfg.usbReturn);else setUsbPeer('')
   }
   cfg.usbRole=i;
   if(board.failure==='角色与连接不匹配'&&usbFits(state.usbPeer)){
    board.failure='';
    if(state.usbPeer==='decoder'&&isPlan())switchOutput('USB DAC');
    if(usbDacActive()&&state.playing)toggle()
   }
   persist4(isPlan()?'':'已保存偏好，连接未改变')
 };
 if(isPlan()&&!usbFits(state.usbPeer,i))return ask4('断开'+peerName()+'？',(usbStorage()?'请先在'+peerName()+'上弹出 TF 卡。':'')+'当前连接需要「'+usbRoles[usbLiveRole()]+'」模式，切换后将断开。','断开并切换',save);
 save()
}
export function setUsbUse(i){
 if(!usbUses[i]||cfg.usbUse===i)return;
 const save=()=>{
   if(usbStorage())releaseExport();
   cfg.usbUse=i;state.usbRate=0;board.failure='';
   if(usbDacActive()){endReceive4(false);if(state.playing)toggle()}
   persist4(isPlan()?'':'仅保存用途，USB 功能未切换')
 };
 if(usbStorage())return ask4('改用 USB DAC？','请先在'+peerName()+'上弹出 TF 卡，再切换至 USB 音频输入。','已弹出',save);
 if(usbDacActive())return ask4('退出 USB DAC？','将停止音频输入。TF 卡需完成检查后才能导出。','切换',save);
 if(isPlan()&&usbInDevice()&&i===1&&state.playing)return ask4('暂停本地播放？','USB DAC 将接管音频输出。','暂停并切换',save);
 save()
}
export function exportBlock(){
 if(!isPlan()||!usbInDevice()||!usbFits(state.usbPeer)||cfg.usbUse!==0||board.failure)return '请先连接电脑或手机并选择文件传输';
 if(!tfWritable())return board.card==='absent'?'未插入 TF 卡':'请换用可写样卡，当前卡禁止导出';
 if(board.sendUntil>Date.now()||board.receive)return '请先结束无线会话';
 if(importing||scan4.job)return '请先停止扫描和文件读取';
 if(state.playing)return '请先暂停本地播放';
 return ''
}
export function beginExport(){
 const reason=exportBlock();
 if(reason)return toast(reason);
 ask4('只读导出样卡？','卸载本地 TF 卡后，仅允许'+peerName()+'读取。退出前请先安全弹出。','只读导出',()=>{
  const issue=exportBlock();if(issue)return toast(issue);
  board.exported=true;refreshCards();paint();toast('TF 卡已独占导出 · 只读')
 })
}
export function endExport(){
 if(!usbStorage())return;
 ask4('已在'+peerName()+'上弹出？','确认后恢复本机访问，并更新曲库。','已弹出',()=>{
  releaseExport();if(cfg.scanMode!==1)scanOnUsbChange();
  persist4('TF 卡已重挂，恢复 ADB')
 })
}
export function usbTimeout(){
 if(!isPlan()||!usbInDevice()||!usbFits(state.usbPeer))return;
 state.usbRate=0;board.failure='切换超时';releaseExport();
 persist4('已回退至 ADB 调试')
}

export function usbConnection(){
 const connected=!!state.usbPeer;
 return `<div class="ioSocket"><button data-act="${connected?'usbStatus':'chooseUsb'}" aria-label="${connected?'连接状态，'+peerName():'模拟连接 USB'}">
 <i>${icon(usbPeers[state.usbPeer]?.[1]||'usbPortIO',26)}</i>
 <span><b>${connected?'USB-C · '+peerName():'USB-C · 未连接'}</b><small>${usbActivity()}</small></span>
 ${connected?'':icon('right',16)}</button>${connected?`<button data-act="detachUsb" aria-label="断开 USB">${icon('ejectIO',19)}<small>断开</small></button>`:''}</div>`
}
export function usbTabs(k,labels,sel){
 return `<div class="ioTabs" role="group" aria-label="${k==='usbRole'?'USB 工作模式':'设备用途'}" data-waiting="${k}">${tabs4(k,labels,sel)}</div>`
}
export function partitionRows(){
 return diskPartitions().map(d=>line4('fmDrive:'+d.name,d.name+' · '+d.format.toUpperCase()+(d.readOnly?' · 只读':''),d.path,chip4('folder',1))).join('')
}
export function otgBlock(){
 if(state.usbPeer!=='disk')return '';
 const mounted=diskPartitions();
 const body=mounted.length?section4(partitionRows()):boardNote('U 盘已插入，未识别挂载点','r140 漏掉了 /tmp/mass_storage/sda1。切换方案预演可查看此分区。','storage','caution');
 return body+section4(line4('inspectDisk','更换模拟 U 盘',diskExamples[board.disk][0],chip4('usbPro',4)))+
  (!isPlan()&&board.disk!=='legacy'?button4('planHere','预演挂载修复','folder','solid'):'')
}

extendConfig(usbDefaults);
for(const [k,v] of Object.entries(usbDefaults))if(typeof cfg[k]!==typeof v)cfg[k]=v;
if(!Number.isInteger(cfg.usbRole)||!usbRoles[cfg.usbRole])cfg.usbRole=0;
if(!Number.isInteger(cfg.usbUse)||!usbUses[cfg.usbUse])cfg.usbUse=0;
if(!outputs.slice(0,2).includes(cfg.usbReturn))cfg.usbReturn=outputs[0];
state.usbPeer='';
state.usbRate=0;
on('toggle',()=>!state.playing&&pauseForUsb());
on('beforeRoute',out=>{
 if(out==='USB DAC'){
   if(!isPlan()||!usbFits('decoder')||state.usbPeer&&state.usbPeer!=='decoder')return true;
   if(cfg.output!=='USB DAC')cfg.usbReturn=outputs.slice(0,2).includes(cfg.output)?cfg.output:outputs.slice(0,2).includes(cfg.wiredOut)?cfg.wiredOut:outputs[0];
   setUsbPeer('decoder')
 }else if(cfg.output==='USB DAC'){
  if(state.playing)toggle();
  setUsbPeer('')
 }
});
on('afterRoute',()=>{
 if(cfg.wiredOut==='USB DAC'&&cfg.output!=='USB DAC')cfg.wiredOut=cfg.usbReturn
});
on('ready',()=>{
 // Never restore a fictional cable, a high line level, or a digital output.
 if(['USB DAC','S/PDIF','3.5 LO','4.4 LO'].includes(cfg.output)){
  switchOutput(cfg.output==='4.4 LO'?outputs[1]:cfg.output==='3.5 LO'?outputs[0]:cfg.usbReturn);savePrefs();paint()
 }
 if(!outputs.slice(0,2).includes(cfg.wiredOut)&&cfg.output==='蓝牙')cfg.wiredOut=cfg.usbReturn
});
on('reset4',()=>{const old=state.usbPeer;Object.assign(cfg,usbDefaults);state.usbPeer='';state.usbRate=0;fire('usbPeerChanged',old,'')});
on('option',key=>{
 if(key==='usbFeedback'&&usbDacActive()){
   state.usbRate=0;toast('USB DAC 已重新连接，等待输入')
 }
 if(!isPlan()&&['usbFeedback','usbDacPower'].includes(key))toast('仅保存偏好，不改变连接和充电')
});
panels4.set('usbPeers',()=>tray('USB-C · 模拟连接',[
 ...(state.usbPeer?[['detachUsb',usbStorage()?'弹出并断开':'断开'+peerName(),'ejectIO']]:[]),
 ...Object.entries(usbPeers).map(([k,[name,ic,r]])=>['attachUsb:'+k,name+(r?' · '+usbRoles[r]:''),ic,state.usbPeer===k])
]));
panels4.set('usbSignal',()=>tray('模拟 USB DAC 输入',usbInputRates.map(rate=>['setSignal:'+rate,rate?'PCM · '+fmtHz(rate):'等待输入','',state.usbRate===rate])));
addActions({
 chooseUsb:()=>openLayer('usbPeers'),attachUsb:id=>changePeer(id),detachUsb:()=>changePeer(''),
 usbRole:i=>setUsbRole(+i),usbUse:i=>setUsbUse(+i),
 usbSignal:()=>{if(usbDacActive())openLayer('usbSignal')},
 setSignal:s=>{if(usbDacActive()&&usbInputRates.includes(+s)){state.usbRate=+s;paint()}},
 usbHelp:()=>openLayer('proHelp',{title:'USB 工作模式',body:[
   'r140 读取连接状态。工作模式、设备用途、充电和反馈选项只保存偏好。',
   '方案预演模拟电脑读取样卡、USB DAC 接收音频和外接解码器。主机态下同一接口无法使用 USB ADB。',
   '所有连接只在网页内模拟。'
 ]}),beginExport,endExport,usbTimeout,loseUsb,
 retryUsb:()=>{board.failure='';if(usbDacActive()){endReceive4(false);if(state.playing)toggle()}paint()},
 swapDisk:id=>chooseDisk(id),
 planHere:()=>switchPlan(!isPlan()),
 inspectDisk:()=>popup4('模拟 U 盘',Object.entries(diskExamples).map(([id,[name]])=>['swapDisk:'+id,name,'storage',state.usbPeer==='disk'&&board.disk===id]))
});
routes.usbStatus=()=>featurePage('USB 连接状态',
 boardNote(usbFunction(),(state.usbPeer?peerName()+' · ':'')+simName()+' · 模拟读数','usbPro')+
 otgBlock()+category('当前连接',boardRead('数据角色',['无数据连接','设备 · Device','主机 · Host'][usbLiveRole()])+
 boardRead('供电方向',usbPowered()?'受电 · Sink':usbLiveRole()===2?'向外供电':'未连接')+
 boardRead('USB 调试',adbLabel())+boardRead('连接功能',usbDacActive()?(state.usbRate?fmtHz(state.usbRate):'等待 PCM 输入'):usbFunction())+
 line4('powerInfo','电池状态',usbChargeText(),chip4('battery',1)))+
 button4('chooseUsb','模拟更换设备','usbPro')+
 (isPlan()&&usbInDevice()&&usbFits(state.usbPeer)&&!board.failure?button4('usbTimeout','模拟切换超时','rewind'):'')+
 (state.usbPeer?button4('loseUsb','模拟直接拔线','ejectIO','warn'):'')+
 hint4('当前连接由模拟外设决定。工作模式偏好与连接状态分开显示。'));
trail.usbStatus=['settings','general4','usb'];
prefHooks.push((t,{f,flag,block,leaf})=>{
 const host=usbLiveRole()===2||!usbLiveRole()&&cfg.usbRole===2;
 const desc=isPlan()?!usbFits(state.usbPeer)?'所选角色与外设不符。请选择「自动」或拔线。':'方案预演 · 只在网页内切换连接。':'仅保存偏好，不切换角色或中断 ADB。';
 const line=(id,label,custom,hint='')=>({...f(id,label,null,0,'',hint),custom});
 const items=[
   block('',[{...line('usbRole','USB 工作模式',()=>usbTabs('usbRole',usbRoles,cfg.usbRole),'自动 设备 OTG 主机 USB-C Type-C'),skipSearch:true}],desc),
   block('',[line('chooseUsb','模拟连接',usbConnection,'充电器 外接解码器 U 盘 硬盘 手机 电脑')])
 ];
 if(!host){
  items.push(block('连接电脑或手机时',[line('usbUse','设备用途',()=>usbTabs('usbUse',usbUses,cfg.usbUse),'文件传输 USB 存储 USB DAC UAC2 MassStorage TF 卡')]));
  if(board.failure&&usbFits(state.usbPeer))items.push(block('已回退至 ADB',[f('retryUsb','重试连接','rotate',0,board.failure)]));
  else if(isPlan()&&usbInDevice()&&usbFits(state.usbPeer)&&!cfg.usbUse){
   const locked=exportBlock();
   items.push(block('仅限样卡',[usbStorage()?f('endExport','安全弹出并重挂','ejectIO',1,'只读导出中'):f('beginExport','只读导出 TF 卡','storage',1,locked?'未就绪':'可导出'),
    ...(!usbStorage()&&locked?[!tfWritable()?f('storageInfo','检查存储','storage',0,tfTitle()):state.playing?f('play','暂停播放','pause',2):scan4.job?f('scan4','停止扫描','rotate',1):f('connect','检查无线会话','wifi',0)]:[])
   ],usbStorage()?'本机已卸载 TF 卡。请先在'+peerName()+'上弹出。':locked||'检查完成，确认后本机将暂停访问 TF 卡。'))
  }
  if(usbDacActive())items.push(block('USB DAC · 预演',[f('usbSignal','模拟音频输入','wavePro',7,state.usbRate?fmtHz(state.usbRate):'等待输入')]));
  if(cfg.usbUse===1)items.push(block('USB DAC · UAC2 偏好',[
    flag('usbDacPower','USB 充电','供电 USB 不充电 手机'),
    flag('usbFeedback','USB DAC feedback','兼容性 反馈')
   ],isPlan()?'仅预演充电和反馈联动，供电策略仍需验证。':'r140 尚未接收 USB 音频，不改变充电状态。'))
 }
 if(state.usbPeer==='disk')items.push(block('外部存储',[{...line('inspectDisk','U 盘分区',otgBlock),skipSearch:true,free:true}]));
 else if(state.usbPeer==='decoder')items.push(block('外接解码器',[f(isPlan()?'dac':'planHere',isPlan()?'查看音频输出':'预演 USB 音频输出','usbPro',4,cfg.output==='USB DAC'?'模拟连接':'未接通')]));
 else items.push(block('外部存储',[f('inspectDisk','接入模拟 U 盘','folder',0,'','OTG 分区 挂载点 文件管理')]));
 items.push(block('',[f('usbStatus','USB 连接状态','usbPro',4,usbLiveRole()?usbRoles[usbLiveRole()]:peerName(),'ADB 角色 供电'),
 f('planHere',isPlan()?'返回 r140 现状':'进入方案预演','rotate',6)]));
 t.usb=leaf('USB 工作模式',items)
});

