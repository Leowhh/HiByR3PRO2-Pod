/**
 * review/board.ts
 * 由 legacy/index.html 拆分：原行 12766-12974
 */
import { power } from '@/engine/core/actions';
import { note, player } from '@/engine/core/audio-engine';
import { $, $$, el, esc, on } from '@/engine/core/dom';
import { down, stopFling } from '@/engine/core/gestures';
import { keep } from '@/engine/core/persistence';
import { signature, toggle } from '@/engine/core/playback';
import { chooseDual, portName, removeJack, routeIndex, selectPort } from '@/engine/core/pro-settings';
import { changePeer, loseUsb, peerName, usbDacActive, usbFunction } from '@/engine/core/usb';
import { icon } from '@/engine/data/icons';
import { wakeBoard } from '@/engine/device/aux-pages';
import { board, cardCases, chooseCard, chooseDisk, diskExamples, diskPartitions, isPlan, simName, switchPlan, tfTitle } from '@/engine/device/board';
import { reference7 } from '@/engine/review/reference';
import { row } from '@/engine/screens/library';
import { keys, root, sizeDeck } from '@/engine/stage/index';
import { cfg, state, view } from '@/engine/state/store';
import { entries, launchDemo } from '@/engine/ui/guide';
import { tryPages5 } from '@/engine/ui/help-content';
import { back, closeOverlay } from '@/engine/ui/nav';

export const bench7=el('boardPanel'),open7=el('panelButton'),curtain7=el('boardCurtain');
export const docked7=matchMedia('(min-width:1060px) and (min-height:594px)');
export const desk7={opened:docked7.matches&&!new URLSearchParams(location.search).has('hidePanel'),
 tab:'main',search:'',status:'',expanded:'',signature:'',scroll:0};
export function boardSpace7(){
 if(!desk7.opened||!docked7.matches||document.body.matches('.focusMode,.bare,.remoteOn4'))return 0;
 return 2*Math.round((bench7.getBoundingClientRect().right+16)/2)
}
export function layoutBoard7(){
 const opened=desk7.opened;
 bench7.hidden=!opened;
 curtain7.hidden=!opened||docked7.matches;
 const overlay=!curtain7.hidden;
 document.body.classList.toggle('boardModal7',overlay);
 bench7.setAttribute('role',overlay?'dialog':'region');
 if(overlay)bench7.setAttribute('aria-modal','true');else bench7.removeAttribute('aria-modal');
 for(const key of ['mast','bench','deck','remote4'])el(key).inert=overlay;
 open7.setAttribute('aria-expanded',String(opened));
 root.style.setProperty('--bench-offset',boardSpace7()/2+'px');
 sizeDeck()
}
export function openBench7(show=true){
 desk7.opened=show;
 layoutBoard7();syncBoard7();
 if(!show){if(document.activeElement===document.body||bench7.contains(document.activeElement))open7.focus({preventScroll:true});return}
 if(!docked7.matches)bench7.querySelector('button')?.focus({preventScroll:true})
}
export function jump7(id){
 if(!tryPages5.has(id))return;
 if(board.sleep)wakeBoard();
 if(!docked7.matches)openBench7(false);
 stopFling();launchDemo(id);syncBoard7()
}
export function routeTitle7(id){
 return entries.flatMap(g=>g[1]).find(x=>x[0]===id)?.[1]||({bt:'蓝牙',wifiPlus:'Wi-Fi',clockZones:'日期与时间'})[id]||'关联页面'
}
export function head7(name,back=''){
 return `<div class="benchHead">${back?`<button data-bench="tab:${back}" aria-label="返回">${icon('back',20)}</button>`:''}<h2>${name}</h2>
 <button data-bench="close" title="收起" aria-label="收起设备模拟">${icon('close',18)}</button></div>`
}
export function item7(action,label,desc,glyph,right='',cls=''){
 return `<button type="button" class="benchItem ${cls}" data-bench="${esc(action)}">
   <i>${icon(glyph,19)}</i><span><b>${esc(label)}</b>${desc?`<small>${esc(desc)}</small>`:''}</span>${right?`<em>${esc(right)}</em>`:''}${icon('right',15)}</button>`
}
export function drawBoard7(){
 const usb=state.usbPeer==='disk'?diskExamples[board.disk][0]:peerName();
 const awake=state.shutdown?'已关机':board.sleep?'浅待机':state.off?'已熄屏':state.locked?'已锁屏':'亮屏';
 const card=board.exported?'已导出':board.card==='observed'?'只读':tfTitle();
 const jack=board.dual?'双插 · '+cfg.output:portName();
 const role=board.receive?'蓝牙接收中':usbDacActive()?'USB DAC 接管中':jack;
 const active=state.usbPeer;
 const note=active==='disk'?diskPartitions().length?'挂载 '+diskPartitions().length+' 个分区':'挂载点未识别':active?usbFunction():'';
 return head7('设备模拟')+`<div class="boardScroll">
  <div class="boardSwitch" role="group" aria-label="演示模式">
   <button data-bench="plan:0" aria-pressed="${!isPlan()}">r140 现状</button>
   <button data-bench="plan:1" aria-pressed="${isPlan()}">方案预演</button>
  </div>
  <p class="benchInfo">${isPlan()?'体验拟议功能，仅在网页中模拟。':'按核查记录模拟，不连接真实设备。'}</p>
  <div class="benchRows">
   ${item7('tab:usb','USB-C','','usbPro',usb)}
   ${note?`<div class="benchLive"><button data-bench="go:usbStatus">${esc(note)} ${icon('right',12)}</button><button data-bench="unplug">拔线</button></div>`:''}
   ${item7('tab:card','TF 卡','','storage',card)}
   ${item7('tab:jack','音频输出','','phones',role)}
   ${item7('power','电源键','','powerIO',awake)}
  </div>
  <button class="previewSleeve" data-bench="go:coverDemo" aria-label="预览无封面歌曲落日回声"><i></i><span><b>落日回声</b><small>无封面歌曲 · 默认封面</small></span>${icon('player',23)}</button>
  <div class="benchRows compare7">${item7('tab:index','功能对照','','queue',reference7.length+' 项')}</div>
  <div class="benchLinks"><button data-bench="go:usb">USB 设置</button><button data-bench="go:fileManager">文件管理</button><button data-bench="go:powerInfo">电池状态</button></div>
 </div>`
}
export function subBoard7(tab){
 const active=state.usbPeer;
 const choices=tab==='usb'?[
   ['disk.stock','原厂 U 盘','/tmp/mass_storage/sda1','storage'],
   ['disk.dual','双分区 U 盘','exFAT + VFAT · 分区 2 只读','storage'],
   ['disk.legacy','常规 U 盘','/usr/data/mnt/udisk_0','storage'],
   ['computer','电脑','设备模式 · 文件传输或 USB DAC','computerIO'],
   ['phone','手机','设备模式 · 对端供电','phoneIO'],
   ['decoder','外接解码器','OTG · USB Audio Out','usbPro'],
   ['charger','充电器','仅供电','powerIO'],
   ...(!active?[]:[['none','拔出连接','模拟意外拔线，导出中请先弹出','ejectIO']])
 ]:tab==='card'?Object.entries(cardCases).map(([k,[name,text]])=>[k,k==='observed'?'只读 · 核查状态':name,text,'storage']):[
   ['0','3.5 mm · PO','单端耳机','phones'],['1','4.4 mm · BAL','平衡耳机','phones'],
   ['both','双插','默认优先 4.4 mm，可在输出页切换','phones'],
   ['5','3.5 mm · LO','线路输出 · 需确认','linePro'],['6','4.4 mm · LO','线路输出 · 需确认','linePro'],
   ['bt','蓝牙发射','模拟配对、编码和耳机音量','bluetooth'],
   ['none','拔出耳机','暂停播放，退出线路输出','ejectIO']
 ];
 const selected=tab==='usb'?(active==='disk'?'disk.'+board.disk:active):tab==='card'?board.card:board.dual?'both':cfg.output==='蓝牙'?'bt':String(routeIndex());
 const name=tab==='usb'?'接入 USB-C':tab==='card'?'更换 TF 卡':'音频输出';
 return head7(name,'main')+`<div class="boardScroll subBoard">
  <div class="benchRows">${choices.map(([key,title,sub,glyph])=>item7(tab+':'+key,title,sub,glyph,'',selected===key?'picked7':'')).join('')}</div>
  <p class="benchInfo">${esc(simName())} · 选择后在播放器中查看</p>
 </div>`
}
export function buildIndex7(){
 const types=[...new Set(reference7.map(x=>x.status))];
 return head7('功能对照','main')+`<div class="benchFilter">
  <label>${icon('search',16)}<input type="search" id="refQuery" maxlength="64" value="${esc(desk7.search)}" placeholder="查找功能或编号" aria-label="搜索功能或编号"></label>
  <select id="refFilter" aria-label="筛选 r140 状态"><option value="">全部状态</option>${types.map(s=>`<option value="${s}" ${desk7.status===s?'selected':''}>${s} · ${reference7.filter(r=>r.status===s).length}</option>`).join('')}</select>
 </div><div id="refCount" aria-live="polite"></div><div id="refList" class="boardScroll"></div>`
}
export function fillIndex7(keep=false){
 const list=el('refList');if(!list)return;
 const keys=desk7.search.toLowerCase().trim().split(/\s+/);
 const rows=reference7.filter(r=>(!desk7.status||desk7.status===r.status)&&keys.every(s=>Object.values(r).join(' ').toLowerCase().includes(s)));
 el('refCount').textContent='r140 核查 · '+rows.length+' / '+reference7.length+' 项';
 const position=keep?list.scrollTop:desk7.scroll;
 list.innerHTML=rows.map(r=>{
   const expanded=desk7.expanded===r.id;
   const hue=({'部分接通':'partial','已接通':'done','仅有设置':'pref','待验证':'check'})[r.status]||'missing';
   return `<article class="refRow ${hue}"><button data-bench="ref:${r.id}" aria-expanded="${expanded}">
    <span><small>${r.id}</small>${esc(r.title)}</span><em>${r.status}</em>${icon('down',13)}</button>
    ${expanded?`<div class="rDetail"><small>${esc(r.scope)}</small><p>${esc(r.detail)}</p><b>验收目标 · ${r.priority}</b><p>${esc(r.target)}</p>
    <button data-bench="go:${r.page}">查看${esc(routeTitle7(r.page))} ${icon('right',14)}</button></div>`:''}
   </article>`
 }).join('')||'<p class="benchInfo">没有匹配的项目</p><button class="emptyFilter" data-bench="clear">清除筛选</button>';
 list.scrollTop=position
}
export function switchTab7(next){
 if(el('refList'))desk7.scroll=el('refList').scrollTop;
 desk7.tab=next;desk7.signature='';syncBoard7();
 if(next!=='main')bench7.querySelector('.benchHead button')?.focus({preventScroll:true})
}
export function syncBoard7(){
 const mode=isPlan()?'方案预演':'r140';
 el('modeTag').textContent=mode;open7.title='设备模拟与功能对照 · '+mode;
 open7.classList.toggle('previewing',isPlan());
 if(!desk7.opened)return;
 const sig=desk7.tab==='index'?'index':JSON.stringify([desk7.tab,board.card,board.disk,board.exported,state.usbPeer,usbFunction(),cfg.output,board.dual,board.sleep,state.off,state.locked,state.shutdown,board.receive,isPlan()]);
 if(desk7.signature===sig)return;
 const focus=bench7.contains(document.activeElement)?document.activeElement.dataset.bench:'';
 desk7.signature=sig;
 bench7.innerHTML=desk7.tab==='main'?drawBoard7():desk7.tab==='index'?buildIndex7():subBoard7(desk7.tab);
 if(desk7.tab==='index')fillIndex7();
 if(focus)bench7.querySelector('[data-bench="'+focus+'"]')?.focus({preventScroll:true})
}
export function boardAction7(action){
 const [key,arg]=action.split(':');
 if(key==='close')return openBench7(false);
 if(key==='tab')return switchTab7(arg);
 if(key==='plan'){
   if(board.sleep)wakeBoard();
   if(state.shutdown)return power();
   if(state.overlay)closeOverlay();
   switchPlan(arg==='1');syncBoard7();return
 }
 if(key==='go')return jump7(arg);
 if(key==='clear'){desk7.search=desk7.status='';desk7.scroll=0;return switchTab7('index')}
 if(key==='ref'){
   desk7.expanded=desk7.expanded===arg?'':arg;fillIndex7(true);
   const row=bench7.querySelector('[data-bench="ref:'+arg+'"]');
   row?.focus({preventScroll:true});
   if(row?.getAttribute('aria-expanded')==='true')row.scrollIntoView({block:'nearest'});
   if(row?.nextElementSibling&&row.nextElementSibling.getBoundingClientRect().bottom>bench7.getBoundingClientRect().bottom)row.scrollIntoView({block:'start'});
   return
 }
 if(key==='power'){
  if(!docked7.matches)openBench7(false);
  if(board.sleep)wakeBoard();else power();
  return
 }
 if(key==='unplug'||key==='usb'&&arg==='none'){
   loseUsb();switchTab7('main');if(!docked7.matches)openBench7(false);return
 }
 switchTab7('main');
 if(!docked7.matches)openBench7(false);
 if(state.overlay)closeOverlay();
 if(key==='usb'){
  if(!['fileManager','usb','usbStatus'].includes(view())||state.locked)jump7(arg.startsWith('disk.')?'usbStatus':'usb');
  if(arg.startsWith('disk.'))chooseDisk(arg.slice(5));else changePeer(arg)
 }
 if(key==='card'){
  if(!['fileManager','storageInfo','wirelessShare','usb'].includes(view())||state.locked)jump7('storageInfo');
  chooseCard(arg)
 }
 if(key==='jack'){
  if(arg==='bt')return jump7('bt');
  jump7('dac');
  if(arg==='both')chooseDual();else if(arg==='none')removeJack();else selectPort(+arg)
 }
 syncBoard7()
}

bench7.addEventListener('click',e=>{
 const b=e.target.closest('[data-bench]');if(b)boardAction7(b.dataset.bench)
});
bench7.addEventListener('input',e=>{
 if(e.target.id!=='refQuery')return;
 desk7.search=e.target.value;desk7.scroll=0;fillIndex7()
});
bench7.addEventListener('change',e=>{
 if(e.target.id!=='refFilter')return;
 desk7.status=e.target.value;desk7.scroll=0;fillIndex7()
});
bench7.addEventListener('keydown',e=>{
 if(e.key==='Escape'){e.preventDefault();e.stopPropagation();if(desk7.tab!=='main')switchTab7('main');else openBench7(false)}
 if(e.key==='Tab'&&!docked7.matches){
   const buttons=$$('button,input,select',bench7);
   if(e.shiftKey&&e.target===buttons[0]){e.preventDefault();buttons.at(-1).focus()}
   else if(!e.shiftKey&&e.target===buttons.at(-1)){e.preventDefault();buttons[0].focus()}
 }
});
curtain7.onclick=()=>openBench7(false);
open7.onclick=()=>openBench7(!desk7.opened);
docked7.addEventListener('change',e=>openBench7(e.matches));
on('sync',syncBoard7);
on('ready',()=>{layoutBoard7();syncBoard7()});

