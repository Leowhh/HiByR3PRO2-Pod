/**
 * core/tickers.ts
 * 由 legacy/index.html 拆分：原行 9329-9364
 */
import { $, $$, layer, motion, on, pages, screen } from '@/engine/core/dom';
import { state } from '@/engine/state/store';
import { anim } from '@/engine/ui/kit';

// Animate glyphs inside the actual clipping width. Keep the same speed in a menu, tray and player.
export const tickers4=new Map();
export function stopLong4(node,detach=true){
 const item=tickers4.get(node);if(!item)return;
 tickers4.delete(node);item.anim.cancel();
 if(!detach)return;
 node.classList.remove('reading4');
 if(item.text.parentNode===node)item.text.replaceWith(...item.text.childNodes)
}
export function readLong4(node,loops=3){
 if(!node||tickers4.has(node)||!node.clientWidth||node.scrollWidth<=node.clientWidth+2||motion.matches||!node.animate||node.firstElementChild||!node.textContent.trim())return;
 const span=document.createElement('span');span.className='longRun4';
 span.append(...node.childNodes);node.append(span);node.classList.add('reading4');
 const distance=Math.max(node.scrollWidth,span.scrollWidth)-node.clientWidth;
 const rtl=getComputedStyle(node).direction==='rtl';
 const slide=Math.max(1000,distance*35),hold=1400,returning=550,duration=slide+2*hold+returning;
 const target=`translateX(${(rtl?1:-1)*distance}px)`;
 const anim=span.animate([{transform:'none',offset:0},{transform:'none',offset:hold/duration},{transform:target,offset:(hold+slide)/duration},{transform:target,offset:1-returning/duration},{transform:'none',offset:1}],{duration,iterations:loops});
 tickers4.set(node,{anim,text:span});
 anim.onfinish=()=>{if(tickers4.get(node)?.anim===anim)stopLong4(node)}
}
export function syncTicker4(){
 for(const [node,{anim}] of tickers4){
  if(!node.isConnected||node.closest('.page')&&node.closest('.page')!==pages.lastElementChild){stopLong4(node,false);continue}
  const visible=!state.off&&!document.hidden&&!screen.classList.contains('podFront4')&&(!pages.contains(node)||!state.overlay&&!state.locked);
  if(!visible&&anim.playState==='running')anim.pause();
  else if(visible&&anim.playState==='paused')anim.play()
 }
}

on('sync',()=>{
 for(const n of $$('.page:last-child .bar h2',pages))readLong4(n);
 if(state.overlay)readLong4($('.trayH strong',layer));
 syncTicker4()
});
document.addEventListener('visibilitychange',syncTicker4);

