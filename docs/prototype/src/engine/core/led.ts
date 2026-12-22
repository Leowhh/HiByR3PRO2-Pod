/**
 * core/led.ts
 * 由 legacy/index.html 拆分：原行 10429-10522
 */
import { note } from '@/engine/core/audio-engine';
import { $, $$, fmtHz, on, pages } from '@/engine/core/dom';
import { leaf } from '@/engine/core/files';
import { toggle } from '@/engine/core/playback';
import { isDSD, isMQA } from '@/engine/core/pro-settings';
import { peerName, usbCharging, usbDacActive, usbStorage } from '@/engine/core/usb';
import { prefHooks } from '@/engine/data/options';
import { cfg, current, state, view } from '@/engine/state/store';
import { register } from '@/engine/ui/extensions';
import { entries } from '@/engine/ui/guide';

// Table from the R3 Pro II guide, section 3. Use *source* metadata.
// Web Audio's system rate and the DSD illustration in settings are not a track.
export const ledTable={
 idle:['普通','淡蓝色','#6495ED'],charge:['充电','红色呼吸','#FF0000'],dsd:['DSD','白色','#FFFFFF'],
 pcm:['≤ 48','黄色','#FFFF00'],hi:['88.2–192','青色','#00FFFF'],ultra:['≥ 352.8','橙色','#FFA500'],
 mqa:['MQA','绿色','#008B00'],studio:['MQA Studio','蓝色','#0000FF'],core:['MQA Core','洋红色','#FF00FF']
};

export let lampPreview='',lampTimer=0,lampContext='';
export function ledForAudio(t){
 const fmt=[t.format,t.mqa].join(' ');
 if(/MQB|MQA[ _-]*Core/i.test(fmt)||/^core$/i.test(t.mqa))return 'core';
 if(/MQA[ _-]*Studio/i.test(fmt)||/^studio$/i.test(t.mqa))return 'studio';
 if(isMQA(t))return 'mqa';
 if(isDSD(t))return 'dsd';
 const hz=Number(t.rate);
 if(hz>0&&hz<=48000)return 'pcm';
 if(hz>=88200&&hz<=192000)return 'hi';
 if(hz>=352800&&Number.isFinite(hz))return 'ultra';
 return 'idle'
}
export function liveLamp(){
 if(!cfg.statusLed)return ['off','已关闭'];
 if(usbCharging())return ['charge',peerName()+'充电中'];
 if(state.shutdown)return ['off','关机'];
 const input=usbDacActive()&&state.usbRate;
 const t=input?{rate:input,format:'PCM'}:state.playing?current():null;
 if(!t)return ['idle',usbStorage()?'文件传输':usbDacActive()?'等待输入':'普通'];
 const key=ledForAudio(t);
 if(['mqa','core','studio','dsd'].includes(key))return ['idle','仅可试亮'];
 return [key,key==='idle'?'普通':key==='core'?'MQA Core (MQB)':key==='dsd'||isMQA(t)?ledTable[key][0]:'PCM '+fmtHz(t.rate)]
}
export function endLampDemo(){
 clearTimeout(lampTimer);lampPreview='';lampContext=''
}
export function showLamp(key){
 if(!cfg.statusLed||!Object.hasOwn(ledTable,key)||view()!=='led')return;
 const was=lampPreview;endLampDemo();
 if(was!==key){
   lampPreview=key;lampContext=lampSource();
   lampTimer=setTimeout(()=>{endLampDemo();syncLamp()},4200)
 }
 syncLamp()
}
export function lampSource(){return [state.playing,state.cur,state.usbPeer,state.usbRate,cfg.usbDacPower,cfg.usbUse].join('/')}
export function syncLamp(){
 const button=$('#side .power');if(!button)return;
 if(lampPreview&&(state.off||state.locked||view()!=='led'||!cfg.statusLed||lampContext!==lampSource()))endLampDemo();
 const [actual,meaning]=liveLamp(),key=lampPreview||actual;
 const color=ledTable[key]?.[2]||'transparent',name=ledTable[key]?.[1]||'关闭';
 const note=lampPreview?'试亮 · '+name:key==='off'?meaning:meaning+' · '+name;
 if(button.dataset.lamp!==key){
   button.dataset.lamp=key;
   document.documentElement.style.setProperty('--io-lamp',color)
 }
 if(button.title!=='电源键 · '+note)button.title='电源键 · '+note;
 if(view()!=='led'&&view()!=='general4')return;
 const scope=pages.lastElementChild;if(!scope)return;
 scope.dataset.lamp=key;
 for(const node of $$('[data-lamp-readout]',scope)){
  const label=node.dataset.lampReadout==='brief'?name:note;
  if(node.textContent!==label)node.textContent=label
 }
 for(const tile of $$('[data-light]',scope)){
  tile.classList.toggle('lit',key===tile.dataset.light);
  tile.setAttribute('aria-pressed',String(lampPreview===tile.dataset.light))
 }
}
export function ledSwatches(){
 const tiles=Object.entries(ledTable).map(([key,[title,name,color]],i)=>{
  const pcm=i>=3&&i<=5,extra=key==='core'?'MQB':pcm?'PCM · kHz':name;
  const label=(pcm?'PCM '+title+' kHz':key==='core'?'MQA Core (MQB)':title)+'，'+name;
  return `<button data-act="testLamp:${key}" data-light="${key}" aria-pressed="false" aria-label="试亮${label}" style="--stone:${color}" ${cfg.statusLed?'':'disabled'}>
   <i></i><b>${title}</b><small>${extra}</small></button>`
 }).join('');
 return `<div class="lampGrid" role="group" aria-label="指示灯颜色">${tiles}</div>`
}
export function ledMaster(){
 return `<button class="lampMaster" data-act="prefFlag:statusLed" aria-label="电源键指示灯" role="switch" aria-checked="${cfg.statusLed}">
 <i class="lampBulb"></i><span>电源键指示灯<small data-lamp-readout aria-live="polite"></small></span>
 <i class="switch ${cfg.statusLed?'on':''}"></i></button>`
}

if(typeof cfg.statusLed!=='boolean')cfg.statusLed=true;
register('testLamp',showLamp);
on('reset4',()=>{endLampDemo();cfg.statusLed=true});
prefHooks.push((t,{f,flag,leaf,block})=>{
 t.led=leaf('LED 指示灯',[
   block('',[{...flag('statusLed','电源键指示灯','夜间 关闭'),custom:ledMaster,skipSearch:true}]),
   block(cfg.statusLed?'点按试亮 · 再点恢复':'灯色说明',[
     {...f('ledLegend','灯色说明',null,0,'','PCM DSD MQA MQB 采样率 呼吸灯'),custom:ledSwatches,skipSearch:true}
   ],cfg.statusLed?'充电优先，其次跟随 PCM 采样率。DSD 和 MQA 仅可试亮。':'指示灯已关闭，充电时也不亮。')
 ])
});

