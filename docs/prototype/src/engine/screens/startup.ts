/**
 * screens/startup.ts
 * 由 legacy/index.html 拆分：原行 9996-10037
 */
import { el, screen } from '@/engine/core/dom';
import { cfg } from '@/engine/state/store';

// A preview holds the final frame without changing the player's theme.
export let startupTimer;
export function closeStartup(){
 clearTimeout(startupTimer);
 el('startup')?.remove()
}
export function showStartup(previewLight){
 closeStartup();
 const held=previewLight!==undefined,light=previewLight??cfg.light;
 const splash=document.createElement('button');
 splash.id='startup';splash.dataset.native='1';
 splash.className=light?'daybreak':'nightfall';
 splash.setAttribute('aria-label','Lyra OS · R3 Pro II · '+(held?'结束启动页预览':'跳过启动画面'));
 // Outline the wordmark to keep the type and spacing identical offline.
 splash.innerHTML=`<svg viewBox="0 -4 564 108" fill="currentColor" aria-hidden="true">
  <title>LYRA OS</title>
  <path d="M0 0H13V90H66V100H0Z M57 0H72L102 46L132 0H145L108 56V100H95V56Z"/>
  <path d="M166 0H203C250 0 251 52 215 58L250 100H234L195 50H201C234 50 233 10 202 10H179V100H166Z"/>
  <path d="M259 100L305 0H314L360 100H346L309 16L272 100Z M290 73L294 64H334L338 73Z"/>
  <g fill="none" stroke="currentColor" stroke-width="6.5">
   <ellipse cx="435" cy="50" rx="45.5" ry="48"/>
   <path d="M557 24C553 -5 500 -6 500 23C500 55 560 40 560 73C560 107 502 106 496 75"/>
  </g>
 </svg><span>R3 Pro II</span>`;
 splash.onclick=closeStartup;
 screen.append(splash);
 if(!held)startupTimer=setTimeout(()=>{
   if(matchMedia('(prefers-reduced-motion: reduce)').matches)return closeStartup();
   splash.classList.add('depart');startupTimer=setTimeout(closeStartup,260)
 },matchMedia('(prefers-reduced-motion: reduce)').matches?950:1800)
}

document.addEventListener('pointerdown',e=>{
 const splash=el('startup');
 if(splash&&!splash.contains(e.target))closeStartup()
},true);
document.addEventListener('keydown',e=>{
 if(!el('startup')||e.metaKey||e.ctrlKey||e.altKey)return;
 closeStartup();
 if(e.key!=='Tab'){e.preventDefault();e.stopImmediatePropagation()}
},true);

