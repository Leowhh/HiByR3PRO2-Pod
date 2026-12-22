/**
 * overlays/quick-sheet.ts
 * 由 legacy/index.html 拆分：原行 10805-10913
 */
import { tap } from '@/engine/core/actions';
import { $, $$, constrain, layer, motion, on, pages, screen } from '@/engine/core/dom';
import { keep } from '@/engine/core/persistence';
import { openLayer } from '@/engine/overlays/layer';
import { keys } from '@/engine/stage/index';
import { state, view } from '@/engine/state/store';
import { anim } from '@/engine/ui/kit';
import { offset3D, offsetMotion, rebound, rectAtScreen } from '@/engine/ui/motion-layout';
import { closeOverlay, navigate } from '@/engine/ui/nav';

// Control Center is a single interactive sheet. Opening and closing use its
// measured height, so it stays attached at the top or the chosen bottom edge.
export let departingQuick=null;
export const sheetSign=n=>n.classList.contains('fromCorner')?1:-1;
export function disposeQuick(){
 if(departingQuick){departingQuick.remove();departingQuick=null}
}
export function sheetAt(n,veil,offset,height){
 n.style.transform=offset3D(0,offset);
 if(veil)veil.style.opacity=String(constrain(1-Math.abs(offset)/height,0,1))
}
export function settleSheet(n,veil,from,to,velocity=0,leaving=false){
 const h=n.offsetHeight;
 n.getAnimations().forEach(a=>a.cancel());veil?.getAnimations().forEach(a=>a.cancel());
 const ms=leaving?260:350,delta=to-from,v=delta?ms*velocity/delta:0;
 sheetAt(n,veil,to,h);
 if(Math.abs(delta)<.4||motion.matches)return null;
 const position=t=>from+delta*Math.min(t,1);
 if(veil)rebound(veil,t=>({opacity:constrain(1-Math.abs(position(t))/h,0,1)}),ms,v,0);
 return rebound(n,t=>({transform:offset3D(0,position(t))}),ms,v,0)
}
export function enterQuick(drag=false){
 const n=$('.quick',layer);if(!n)return;
 const old=departingQuick&&!departingQuick.classList.contains('toEditor')&&$('.quick',departingQuick);
 const y=old&&sheetSign(n)===sheetSign(old)?offsetMotion(old,'y'):sheetSign(n)*n.offsetHeight;
 disposeQuick();
 if(drag)sheetAt(n,$('.veil',layer),y,n.offsetHeight);
 else settleSheet(n,$('.veil',layer),y,0)
}
// Move the live sheet, including its sliders, out of the action tree before
// animating. A subsequent drag can intercept a dismissal but not navigation.
export function detachQuick(){
 const panel=$('.quick',layer),veil=$('.veil',layer);
 if(!panel||motion.matches||!panel.animate||state.off)return;
 const from=offsetMotion(panel,'y');
 disposeQuick();
 const box=document.createElement('div');box.className='departingQuick';box.inert=true;
 box.setAttribute('aria-hidden','true');screen.append(box);
 if(veil)box.append(veil);
 box.append(panel);
 for(const item of $$('[data-act],[data-slider],[id],[data-touch]',box)){
   for(const attr of ['data-act','data-slider','data-touch','id'])item.removeAttribute(attr)
 }
 return {panel,veil,box,from}
}
export function retireQuick(box,animation){
 departingQuick=box;
 const retire=()=>{box.remove();if(departingQuick===box)departingQuick=null};
 if(animation){animation.onfinish=retire;animation.oncancel=retire}else retire()
}
export function leaveQuick(velocity=0){
 const sheet=detachQuick();if(!sheet)return;
 const {panel,veil,box,from}=sheet;
 retireQuick(box,settleSheet(panel,veil,from,sheetSign(panel)*panel.offsetHeight,velocity,true))
}
// Long-press the gear: take the same five shortcuts directly into their
// editor. Drawing the destination first avoids a flash of the page underneath.
export function showQuickEditor(){
 const sheet=detachQuick();
 if(!sheet)return tap('quickPrefs');
 const {panel,box}=sheet;
 box.classList.add('toEditor');
 const keys=$$('.quickPair>button',panel),start=keys.map(rectAtScreen);
 if(view()==='quickPrefs')closeOverlay();else navigate('quickPrefs',{},'');
 const page=pages.lastElementChild,scroll=$('.pList',page);
 if(scroll)scroll.scrollTop=0;
 const dest=$$('.quickEditor [data-motion]',page).map(rectAtScreen);
 if(keys.length!==dest.length){box.remove();return}
 for(const child of panel.children)if(!child.classList.contains('quickPair')){
   child.style.opacity='0';
   anim(child,[{opacity:1,transform:'none'},{opacity:0,transform:offset3D(0,-18)}],92)
 }
 keys.forEach((node,i)=>{
   const a=start[i],b=dest[i];
   rebound(node,t=>({transform:offset3D((b.x-a.x)*t,(b.y-a.y)*t)+
    ' scale('+(1+(b.w/a.w-1)*t)+','+(1+(b.h/a.h-1)*t)+')'}),330,0,.55)
 });
 box.style.opacity='0';
 retireQuick(box,anim(box,[{opacity:1},{opacity:1,offset:.34},{opacity:0}],315,'linear'))
}
export function grabQuick(g){
 if(g.kind==='openQuick')openLayer('quick',{drag:true,below:!!g.fromBelow});
 const n=$('.quick',layer);if(!n)return;
 g.node=n;g.sheetSign=sheetSign(n);g.sheetHeight=n.offsetHeight;
 g.sheetStart=offsetMotion(n,'y');g.veil=$('.veil',layer);
 n.getAnimations().forEach(a=>a.cancel());g.veil?.getAnimations().forEach(a=>a.cancel());
 n.classList.add('following')
}
export function slideQuick(g,dy){
 if(!g.node?.isConnected)return;
 const distance=constrain((g.sheetStart+dy)*g.sheetSign,0,g.sheetHeight);
 g.sheetY=distance*g.sheetSign;
 sheetAt(g.node,g.veil,g.sheetY,g.sheetHeight)
}
export function releaseQuick(g,valid,vy){
 if(!g.node?.isConnected||state.overlay!=='quick')return;
 g.node.classList.remove('following');
 const opening=g.kind==='openQuick',h=g.sheetHeight;
 const now=g.sheetY??g.sheetStart,offset=Math.abs(now),velocity=vy*g.sheetSign;
 const predicted=offset+constrain(velocity,-2.5,2.5)*125;
 let keep=opening?predicted<h*.71:predicted<h*.28;
 if(Math.abs(velocity)>.52&&Math.abs(now-g.sheetStart)>16)keep=velocity<0;
 if(!valid)keep=!opening;
 if(!keep)closeOverlay(true,valid?vy:0);
 else settleSheet(g.node,g.veil,now,0,valid?vy:0)
}

on('render',disposeQuick);

