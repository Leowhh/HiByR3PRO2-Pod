/**
 * device/wireless.ts
 * 由 legacy/index.html 拆分：原行 7085-7262
 */
import { tap } from '@/engine/core/actions';
import { constrain, el, on } from '@/engine/core/dom';
import { importing } from '@/engine/core/files';
import { toggle } from '@/engine/core/playback';
import { outputs, switchOutput } from '@/engine/core/prefs-model';
import { hasActiveSource, headphones, portName } from '@/engine/core/pro-settings';
import { scan4 } from '@/engine/core/scan';
import { usbDacActive, usbStorage } from '@/engine/core/usb';
import { icon } from '@/engine/data/icons';
import { planLink } from '@/engine/device/aux-pages';
import { board, boardNote, boardRead, isPlan, tfBlock, tfTitle, tfWritable } from '@/engine/device/board';
import { boardUpdating } from '@/engine/device/recovery';
import { row } from '@/engine/screens/library';
import { cfg, scene, state, view } from '@/engine/state/store';
import { addActions, ask4, button4, chip4, declare, drawOn4, extendConfig, featurePage, flag4, hint4, input4, line4, persist4, popup4, register, toggle4 } from '@/engine/ui/extensions';
import { toast } from '@/engine/ui/kit';
import { navigate } from '@/engine/ui/nav';
import { category } from '@/engine/ui/prefs';
import { paint, routes } from '@/engine/ui/render';

// Isolated, deterministic peers. No Bluetooth or networking APIs and no credential field.

export const btList4=['STANMORE III','WH-1000XM5','AirPods Pro'];
export const networks4=['Studio 5F','Living Room'];
export const codecs4=['自动','SBC','AAC','aptX','LDAC'];
export const peerCaps4=[['SBC'],['LDAC','AAC','SBC'],['AAC','SBC']];
export const radioIP4=()=>cfg.net&&cfg.wifi?'192.0.2.'+(11+Math.max(0,networks4.indexOf(cfg.wifi))):'';
export const btChannel4=()=>scene().channel==='bt'||view()==='bt';
export const headset4=()=>cfg.linked?cfg.headsetLevels[cfg.linked]??40:0;
export function btNegotiated4(){
 if(!cfg.bt||!cfg.linked)return '';
 const supported=peerCaps4[btList4.indexOf(cfg.linked)]||['aptX','SBC'];
 const chosen=isPlan()&&codecs4[cfg.sendCodec];
 return supported.includes(chosen)?chosen:supported[0]
}
export function btFormat4(){
 const codec=btNegotiated4();
 return codec?codec+' · '+(codec==='LDAC'?'96':'48')+' kHz':'待连接'
}
export function btPage4(){return connection4(true)}
export function wifiPage4(){return connection4(false)}
export function showRadio4(){
 if(!cfg.linked)return '';
 const chosen=isPlan()&&cfg.sendCodec?codecs4[cfg.sendCodec]:'';
 return category('耳机 · 模拟协商',
   boardRead('当前编码',btFormat4())+
   (isPlan()?line4('codecChoice','编码偏好',codecs4[cfg.sendCodec],chip4('hiRes',4)):'')+
   `<div class="rLevel"><b>耳机音量</b><button data-act="headset:down" aria-label="降低耳机音量" ${headset4()===0?'disabled':''}>−</button><span>${headset4()}</span><button data-act="headset:up" aria-label="提高耳机音量" ${headset4()===100?'disabled':''}>+</button></div>`+
   boardRead('耳机电量','未报告'),
   chosen&&chosen!==btNegotiated4()?'对端不支持 '+chosen+'，已回退到 '+btNegotiated4()+'。':'耳机音量单独记忆。此处不调节浏览器音量。')
}
export function connection4(bt){
 const key=bt?'bt':'net',chosen=bt?cfg.linked:cfg.wifi,title=bt?'蓝牙':'Wi-Fi';
 const known=bt?cfg.knownBt4:cfg.knownWifi4;
 const others=(bt?btList4:networks4).filter(n=>!known.includes(n));
 const row=x=>line4('connect:'+x,x,chosen===x?'已连接':known.includes(x)?bt?'已配对':'已保存':'',chip4(bt?'phones':'wifi',chosen===x?1:0),chosen===x?icon('tick',19):'');
 const list=cfg[key]&&(!bt||!board.receive)?(
  (known.length?category(bt?'我的设备':'我的网络',known.map(row).join('')+(!bt&&isPlan()?line4('manageNetworks','管理已知网络','',chip4('settings',6)):'')):'')+
  (bt?showRadio4():chosen?category('网络状态',boardRead('IP 地址',radioIP4())+line4('wirelessShare','无线传歌',sharing4()?'已开启':'',chip4('wifi',0)),'示例地址，不访问真实网络。'):'')+
  category(bt?'附近设备':'可用网络',others.map(row).join('')+(bt||isPlan()?line4('addPeer4:'+key,bt?'模拟其他设备':'加入隐藏网络','',chip4('plus',6)):'')+
   line4('refreshPeers','重新扫描','',chip4('rotate',6)))):'';
 const receiver=bt&&cfg.bt?category('音频',board.receive?boardRead('手机 · 模拟','AAC · 双声道 PCM')+boardRead('本机输出',portName()):flag4('autoBT','自动重连'),
   board.receive?'本地播放已暂停。退出后恢复发射，音乐保持暂停。':isPlan()?'可切换为接收端，用播放器收听手机音频。':'当前只支持发射，接收和编码偏好尚未接通。')+
   (isPlan()?button4('receiveBT',board.receive?'退出蓝牙接收':'接收手机音频','bluetooth','solid'):''):'';
 return featurePage(title,category('',toggle4('flip:'+key,title,cfg[key],chip4(bt?'bluetooth':'wifi',0)))+
   (board.receive&&bt?boardNote('蓝牙接收中','正在使用本机耳机输出 · 方案预演','bluetooth','green'):'')+
   list+receiver+hint4(bt?'模拟配对。长按已配对的设备可忘记连接。':isPlan()?'模拟联网。长按已保存的网络可忘记连接。':'仅模拟选网、连接和重连，不需要真实密码。'))
}
export function restoreWired4(){
 if(state.playing)toggle();
 switchOutput(outputs.slice(0,2).includes(cfg.wiredOut)?cfg.wiredOut:outputs[0])
}
export function linkAction4(x,verified=false){
 const bt=btChannel4(),key=bt?'knownBt4':'knownWifi4';
 if(!x||['__proto__','constructor','prototype'].includes(x))return toast('请换一个名称');
 if(bt){
  if(hasActiveSource()||boardUpdating())return toast('请先退出当前会话');
  if(cfg.linked===x){
   restoreWired4();cfg.lastPeer=''
  }else{
   cfg.bt=true;cfg.lastPeer=x;switchOutput('蓝牙',x);
  }
 }else{
  if(!verified&&!cfg.knownWifi4.includes(x)){
   const pending=scene();pending.network=x;
   return popup4(x,[['joinDemo:ok','使用示例密码加入','lock'],['joinDemo:error','模拟密码错误','info']])
  }
  stopShare4();cfg.net=true;cfg.wifi=cfg.wifi===x?'':x
 }
 cfg[key]=[x,...cfg[key].filter(name=>name!==x)].slice(0,48);
 persist4((bt?cfg.linked:cfg.wifi)?'已模拟连接'+(bt?' · 音量 '+cfg.vol:''):'已断开')
}
export function forgetLink4(value){
 const [key,i]=value.split(','),bt=key==='bt',names=bt?cfg.knownBt4:cfg.knownWifi4,x=names[+i];
 if(!x||!bt&&!isPlan())return;
 ask4('忘记'+(bt?'设备':'网络')+'？',x,'忘记',()=>{
  names.splice(+i,1);
  if(bt){
   if(cfg.linked===x)restoreWired4();if(cfg.lastPeer===x)cfg.lastPeer='';
   delete cfg.outputLevels[x];delete cfg.outputEq[x];delete cfg.headsetLevels[x]
  }else if(cfg.wifi===x){stopShare4();cfg.wifi=''}
  persist4('已忘记')
 })
}
export function endReceive4(reconnect=true){
 if(!board.receive)return;
 board.receive=false;
 const previous=board.lastSender;
 board.lastSender='';
 if(reconnect&&cfg.bt&&previous&&cfg.knownBt4.includes(previous))switchOutput('蓝牙',previous)
}
export function receiveBT(){
 if(!isPlan()||!cfg.bt)return;
 if(board.receive){endReceive4();persist4('已恢复发射');return}
 if(usbDacActive()||usbStorage()||boardUpdating()||board.sleep)return toast('请先结束当前会话');
 if(!headphones()&&!cfg.linked)return toast('请先连接本机耳机');
 ask4('接收手机音频？','本地音乐将暂停。手机将通过本机耳机输出，退出后恢复发射。','接收',()=>{
  board.lastSender=cfg.linked;
  if(cfg.linked)restoreWired4();
  if(state.playing)toggle();
  board.receive=true;persist4()
 })
}

export const sharing4=()=>board.sendUntil>Date.now();
export function shareReason4(){
 if(!isPlan())return 'r140 尚未接通局域网传歌。';
 if(!radioIP4())return '请先加入 Wi-Fi 网络。';
 if(!tfWritable())return tfBlock();
 if(boardUpdating()||board.receive||usbDacActive()||board.sleep||scan4.job||importing)return '请先结束当前会话。';
 return ''
}
export function stopShare4(){
 clearTimeout(board.sendTimer);board.sendUntil=0;board.sendTimer=0
}
export function shareTick4(){
 if(!board.sendUntil)return;
 if(!sharing4()||!radioIP4()||!tfWritable()){
  stopShare4();drawOn4('wirelessShare','connect');return
 }
 const node=el('shareTime4'),seconds=Math.ceil((board.sendUntil-Date.now())/1000);
 if(node)node.textContent=Math.floor(seconds/60)+':'+String(seconds%60).padStart(2,'0');
 board.sendTimer=setTimeout(shareTick4,500)
}

extendConfig({knownWifi4:[],knownBt4:[],sendCodec:0,headsetLevels:{}});
on('hold',b=>{
 const a=b?.dataset.act||'';
 if(a==='flip:bt'||a==='flip:net'){
  if(state.overlay==='quick'){tap(a.slice(5));return true}
 }
 if(a.startsWith('connect:')){
  const bt=btChannel4(),names=bt?cfg.knownBt4:cfg.knownWifi4,i=names.indexOf(a.slice(8));
  if(i>=0){if(!bt&&!isPlan())toast('已知网络管理可在方案预演中体验');else forgetLink4((bt?'bt':'net')+','+i);return true}
 }
});
addActions({
 connect:arg=>{if(arg)linkAction4(arg);else navigate('connect')},
 addPeer4:k=>{
  if(k==='net'&&!isPlan())return;
  input4(k==='bt'?'设备名称':'隐藏网络名称',k==='bt'?'蓝牙耳机':'示例 SSID','',v=>linkAction4(v.normalize('NFC')),32)
 },
 joinDemo:result=>{
   const name=scene().network;delete scene().network;
   if(!name||btChannel4()||!cfg.net)return;
   if(result==='error')return toast('密码错误 · 请重试');
   if(result==='ok')linkAction4(name,true)
 },
 manageNetworks:()=>{if(isPlan())popup4('选择要忘记的网络',cfg.knownWifi4.map((name,i)=>['forgetLink4:net,'+i,name,'wifi']))},
 refreshPeers:()=>{paint();toast('扫描完成 · 模拟')},
 headset:s=>{if(cfg.linked){cfg.headsetLevels[cfg.linked]=constrain(headset4()+(s==='up'?5:-5),0,100);persist4()}},
 codecChoice:()=>{if(isPlan())popup4('编码偏好',codecs4.map((name,i)=>['preferCodec:'+i,name,'hiRes',cfg.sendCodec===i]))},
 preferCodec:i=>{if(isPlan()&&codecs4[+i]){cfg.sendCodec=+i;persist4()}},
 receiveBT,forgetLink4
});
routes.connection=()=>connection4(scene().channel==='bt');
declare('bt','蓝牙',['settings'],'连接与系统','模拟配对、重连、忘记设备和单独音量记忆。','bluetooth',btPage4);
declare('wifiPlus','Wi-Fi',['settings'],'连接与系统','模拟加入网络、错误提示和已保存网络重连。','wifi',wifiPage4);
routes.wirelessShare=()=>{
 const reason=shareReason4(),live=sharing4();
 return featurePage('无线传歌',
  boardNote(live?'模拟接收中':isPlan()?'限时传歌':'无线传歌未接通',live?'到期将自动关闭，断网或移除卡片会立即结束。':reason||'主动开启后，模拟会话仅持续 5 分钟。','wifi',live?'green':'')+
  category('本地网络',line4('net','Wi-Fi',cfg.wifi||'未连接',chip4('wifi',0))+
    line4('storageInfo','接收位置','TF 卡 · '+tfTitle(),chip4('storage',4))+
    (live?'<div class="rRead"><b>剩余时间</b><span id="shareTime4">…</span></div>':''),
    '网页不启动网络服务或接收文件。局域网播放和共享目录尚未接入。')+
    (isPlan()&&(!reason||live)?button4('sendToggle',live?'停止传歌':'开启 5 分钟','wifi','solid'):'')+planLink())
};
register('sendToggle',()=>{
 if(sharing4())stopShare4();
 else{
  const reason=shareReason4();if(reason)return toast(reason);
  board.sendUntil=Date.now()+300000;shareTick4()
 }
 paint()
});
on('reset4',()=>{stopShare4();Object.assign(cfg,{knownWifi4:[],knownBt4:[],sendCodec:0,headsetLevels:{}})});
extendConfig({battery4:86,offTimeout:0});

