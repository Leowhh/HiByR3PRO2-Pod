/**
 * core/device-tick.ts
 * 由 legacy/index.html 拆分：原行 6346-6381
 */
import { exportData, mergeData } from '@/engine/core/data-port';
import { updateWarmth } from '@/engine/core/display';
import { screen } from '@/engine/core/dom';
import { energyTick } from '@/engine/core/energy';
import { gesture } from '@/engine/core/gestures';
import { autoLimit4 } from '@/engine/core/power';
import { runSaver } from '@/engine/core/saver';
import { field } from '@/engine/data/options';
import { board, peerBusy } from '@/engine/device/board';
import { boardUpdating } from '@/engine/device/recovery';
import { tray } from '@/engine/overlays/quick';
import { cfg, state, view } from '@/engine/state/store';
import { remember } from '@/engine/ui/nav';
import { prefRow } from '@/engine/ui/prefs';
import { paint } from '@/engine/ui/render';
import { slider } from '@/engine/ui/rows';

// Hardware interactions are view-model simulations. They never open a network or USB connection.
export let lastUse=Date.now(),lastIdle=Date.now(),lastDeviceTick=0;
export function signalUse(){lastUse=lastIdle=Date.now();}

export function deviceTick(){
 const now=Date.now();if(now-lastDeviceTick<700)return;
 lastDeviceTick=now;updateWarmth();energyTick();
 if(state.playing)lastIdle=now;
 if(state.shutdown)return;
 const idle=autoLimit4(),off=[0,15,30,60,180,300][cfg.screenTime];
 if(idle&&!state.playing&&!state.usbPeer&&!peerBusy()&&!board.sleep&&!boardUpdating()&&now-lastIdle>=idle*60000){
   state.shutdown=true;state.off=true;state.locked=true;remember();paint();return
 }
 const awake=cfg.smartAwake&&state.playing&&['lyrics','info','now','artView'].includes(view())&&!state.locked;
 runSaver(now,off,awake);
 if(off&&!state.off&&!gesture&&now-lastUse>off*1000&&!awake){
   state.off=true;state.locked=true;remember();paint();
 }
}
export const settingLink=(act,label,ico,i=0,s='')=>prefRow(field(act,label,ico,i,s));
export function sourceLayer(name,arg){
 if(name==='dataReady')return tray('合并资料 · 冲突保留本机',[['mergeData','仅合并收听资料','import'],...(arg.layout?[['restoreLayout','合并并替换主屏布局','home']]:[]),['close','取消','close']]);
 return ''
}
export function sourceAction(k,arg,shade){
 switch(k){
  case 'exportData':exportData();break;
  case 'mergeData':case 'restoreLayout':mergeData(shade,k==='restoreLayout');break;
  default:return false
 }
 return true
}

for(const key of ['pointerdown','wheel','keydown','input'])document.addEventListener(key,signalUse,{capture:true,passive:true});
screen.addEventListener('change',e=>{if(e.target.dataset.slider==='unlock'&&state.locked)e.target.value='0'});

