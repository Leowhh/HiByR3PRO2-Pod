/**
 * core/audio-mix.ts
 * 由 legacy/index.html 拆分：原行 11300-11415
 */
import { ac, stopSource, updateSound } from '@/engine/core/audio-engine';
import { $, $$, constrain, on, pages, screen } from '@/engine/core/dom';
import { down } from '@/engine/core/gestures';
import { cancelBlend } from '@/engine/core/media-deck';
import { step } from '@/engine/core/playback';
import { canShape, portName } from '@/engine/core/pro-settings';
import { studioStock4 } from '@/engine/core/tone-banks';
import { formatHz, samples, seedParam, toneResponse } from '@/engine/core/tone';
import { icon } from '@/engine/data/icons';
import { bands, toneDefaults } from '@/engine/data/tone-presets';
import { eqHeader4 } from '@/engine/screens/eq-bank';
import { cfg, current, scene, state, view } from '@/engine/state/store';
import { addActions, button4, featurePage, flag4, persist4, popup4 } from '@/engine/ui/extensions';
import { cmd, playBtn } from '@/engine/ui/kit';
import { category } from '@/engine/ui/prefs';
import { routes } from '@/engine/ui/render';
import { dbLabel, slider } from '@/engine/ui/rows';
import { esc } from '@/engine/core/dom';
import { savePrefs } from '@/engine/core/save';

// Stereo matrix, transport ramps and the ten-band graphic equalizer.
export let colourNodes=[],envelope=null,stopTimer=null;
// 跨模块写入通过 setter 完成：ESM 的 import 绑定只读。
export const setColourNodes=(v)=>{colourNodes=v};
export const setEnvelope=(v)=>{envelope=v};
export function endTransportFade(level=1){
 clearTimeout(stopTimer);stopTimer=null;
 if(envelope){envelope.gain.cancelScheduledValues(ac.currentTime);envelope.gain.setValueAtTime(level,ac.currentTime)}
}
export function startFade(){
 if(!envelope||!cfg.fadeEdges)return;
 const a=envelope.gain,now=ac.currentTime;
 a.cancelScheduledValues(now);a.setValueAtTime(.0001,now);a.linearRampToValueAtTime(1,now+.32)
}
export function softStop(){
 if(!cfg.fadeEdges||!envelope)return stopSource();
 cancelBlend();
 const a=envelope.gain,now=ac.currentTime;
 a.cancelScheduledValues(now);a.setValueAtTime(a.value,now);a.linearRampToValueAtTime(0,now+.24);
 const token=state.token;clearTimeout(stopTimer);
 stopTimer=setTimeout(()=>{if(!state.playing&&state.token===token)stopSource(true)},255)
}
export function widthValue(){return cfg.widthOn&&!cfg.mono?cfg.widthAmount/100:0}
export function toneWidth(channel){
 const w=widthValue();
 return (channel?1+w*.5:-w*.5)/(1+Math.max(0,w))
}
export function ensureEQMode(){if(cfg.peqOn||cfg.eqOn)cfg.graphicOn=false}
export function graphicProfile(){
 if(!cfg.graphicOn||!canShape(current(),192000))return null;
 return seedParam(cfg.graphicVals)
}
export function proSwitch(key,label){
 return `<button data-act="prefFlag:${key}" role="switch" aria-label="${esc(label)}" aria-checked="${!!cfg[key]}" class="switchPro"><i class="switch ${cfg[key]?'on':''}"></i></button>`
}
export function widthDisplay(){
 const amount=cfg.widthOn?cfg.widthAmount:0;
 const a=27+Math.round(20*amount/100),b=64;
 let wave='';
 for(const s of [-1,1]){
  const x=142+a*s;
  for(let i=0;i<7;i++)wave+=`<ellipse rx="${33+i*3.5}" ry="${19+i*4.9}" cx="${x}" cy="${b}" transform="rotate(${s*33} ${x} ${b})" stroke-opacity="${.96-i*.115}"/>`
 }
 return `<svg role="img" aria-label="声场宽度示意" viewBox="0 0 284 128" stroke="currentColor" fill="none" stroke-width="1.3">${wave}<g fill="currentColor" stroke="none" font-size="13" text-anchor="middle"><text x="23" y="69">L</text><text x="261" y="69">R</text></g></svg>`
}

export const banksPro=[['平直',Array(10).fill(0)],...toneDefaults,...studioStock4.filter(r=>['流行','摇滚','爵士'].includes(r[0]))];
export const graphicBank=()=>banksPro.find(([,a])=>a.every((n,i)=>n===cfg.graphicVals[i]))?.[0]||'自定义';
export function drawGraphic(){
 const p=seedParam(cfg.graphicVals);
 const response=toneResponse(p).curves[0];
 const pts=response?Array.from(response,(g,i)=>((i/(samples.length-1))*264+12).toFixed(1)+','+(40-constrain(g,-16,16)*2.1).toFixed(1)).join(' '):'12,40 276,40';
 return `<svg viewBox="0 0 288 80" fill="none" stroke="currentColor" aria-label="十段 EQ 频响" role="img">
  <path stroke="var(--muted)" stroke-opacity=".23" stroke-dasharray="2 3" d="M12 15H276M12 40H276M12 65H276M100 7V73M188 7V73"/>
  <polygon stroke="none" fill="currentColor" fill-opacity=".09" points="12,40 ${pts} 276,40"/><polyline points="${pts}" stroke-linejoin="round" stroke-width="2.3"/></svg>`
}
export function graphicPage(){
 const ok=canShape(current(),192000),bands=seedParam().bands;
 const strips=[0,5].map(start=>`<div class="sliderBank">${bands.slice(start,start+5).map(({f},j)=>{
  const i=start+j,v=cfg.graphicVals[i];
  return `<label class="stripPro"><output data-val="graph${i}">${dbLabel(v)}</output><div><input type="range" data-slider="graph${i}" min="-12" max="12" step=".5" aria-label="${f} Hz 增益" value="${v}"></div><b>${formatHz(f)}</b></label>`
 }).join('')}</div>`).join('');
 return eqHeader4(3,cmd('graphicExtras','均衡器选项','more',21))+`<div class="labBar">${playBtn('studioPlay')}<button data-act="graphicReset">${icon('rewind',17)}重置</button><button data-bank data-act="graphicBank">${graphicBank()}${icon('down',13)}</button>${proSwitch('graphicOn','启用十段均衡')}</div>
 <div class="chartPro">${drawGraphic()}</div>
 <div class="scroll bankPro" data-touch="scroll">${strips}</div>
 <div class="bankKeys">${[0,1].map((n)=>`<button data-act="graphPage:${n}" aria-pressed="${(scene().side||0)===n}">${n?'1k – 16k':'31 – 500'} Hz</button>`).join('')}</div>
 <button class="limPro ${ok?'':'rejected'}" data-act="explainPro:eq">${ok?'±12 dB · 最高 192 kHz · DSD / MQA 除外':'采样率或格式不适用 · 已暂停 EQ'}</button>`
}

export function activateTen(){
 cfg.eqOn=cfg.peqOn=false;cfg.graphicOn=true
}
export function selectBank(i){
 if(!banksPro[i])return;
 cfg.graphicVals=banksPro[i][1].slice();activateTen();updateSound();persist4()
}

export function bindGraphic(page){
 const box=$('.bankPro',page);if(!box)return;
 box.scrollLeft=(scene().side||0)*box.clientWidth;
 box.onscroll=()=>{
  if(view()!=='graphic'||page!==pages.lastElementChild)return;
  scene().side=+(box.scrollLeft>box.clientWidth/2);
  $$('.bankKeys button',page).forEach((b,i)=>b.setAttribute('aria-pressed',String(i===scene().side)))
 }
}

export function enableShape(n,k){
 cfg[k]=true;
 const sw=$('[role="switch"]',n.closest('.page'));
 sw?.setAttribute('aria-checked','true');sw?.querySelector('.switch')?.classList.add('on')
}

routes.spatial=()=>featurePage('声场',`<div class="widthPro">${widthDisplay()}</div>`+category('',flag4('widthOn','声场扩展')+slider('widthAmount','立体声宽度','fieldPro',cfg.widthAmount,-100,100),cfg.mono?'正在使用单声道。恢复立体声后生效。':'负值收窄，正值拓宽。网页通过左右声道混合近似试听。')+button4('widthReset','恢复原始宽度','rewind'),playBtn('studioPlay'));
routes.graphic=graphicPage;
addActions({
 widthReset:()=>{cfg.widthAmount=0;cfg.widthOn=false;updateSound();persist4()},
 graphicBank:()=>popup4('十段均衡预设',banksPro.map(([n],i)=>['chooseGraphic:'+i,n,'',n===graphicBank()])),
 chooseGraphic:i=>selectBank(+i),graphicReset:()=>selectBank(0),
 graphicExtras:()=>popup4('十段均衡',[['output','输出配置 · '+portName(),'phones'],['graphicBank','选择预设','curve'],['explainPro:eq','采样率与音效','info']]),
 graphPage:n=>{const box=$('.page:last-child .bankPro',pages);if(box)box.scrollLeft=box.clientWidth*(+n)}
});
on('option',(k,v)=>{
 if(k==='graphicOn'){
  if(v)activateTen();
  updateSound()
 }
});
screen.addEventListener('input',event=>{
 const n=event.target,id=n.dataset.slider;if(!id)return;
 if(id==='widthAmount'){
  enableShape(n,'widthOn');const line=$('.widthPro',pages.lastElementChild);
  if(line)line.innerHTML=widthDisplay()
 }else if(/^graph\d$/.test(id)){
  cfg.graphicVals[+id.at(-1)]=+n.value;activateTen();enableShape(n,'graphicOn');
  $('.chartPro',pages.lastElementChild).innerHTML=drawGraphic();
  $('[data-bank]',pages.lastElementChild).innerHTML=graphicBank()+icon('down',13)
 }else return;
 if(id!=='widthAmount')n.closest('label').querySelector('output').textContent=dbLabel(+n.value);
 updateSound();savePrefs()
});

