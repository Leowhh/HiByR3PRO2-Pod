/**
 * ui/motion-layout.ts
 * 由 legacy/index.html 拆分：原行 10523-10804
 */
import { $, $$, constrain, easing, motion, on, pages, screen } from '@/engine/core/dom';
import { gesture } from '@/engine/core/gestures';
import { initial } from '@/engine/core/library';
import { finished, toggle } from '@/engine/core/playback';
import { deskCell } from '@/engine/data/home-widgets';
import { itemWidth, rowOf } from '@/engine/data/home';
import { refreshTrack } from '@/engine/overlays/layer';
import { quickGrid, useQuick } from '@/engine/overlays/quick-actions';
import { commitPlacement, placement } from '@/engine/screens/desktop';
import { row } from '@/engine/screens/library';
import { keys, root, screenScale } from '@/engine/stage/index';
import { cfg, current, state, view } from '@/engine/state/store';
import { cover, toast } from '@/engine/ui/kit';
import { clockTick, paint, progress, renderMark, renderStatus, syncPlay } from '@/engine/ui/render';

// All gesture distances are logical pixels. Pointer tracking is 1:1, with
// springs only for unheld views or after release. Sample the damped response
// into compositor keyframes; no requestAnimationFrame layout loop is needed.
export function rebound(node,frame,ms=315,velocity=0,amount=1){
 if(!node||motion.matches||!node.animate)return null;
 const count=Math.ceil(ms/9),damping=7.6,frequency=5.4;
 const v=constrain(velocity,-1.4,5.1);
 const keys=Array.from({length:count+1},(_,i)=>{
   const t=i/count;
   let s=1-Math.exp(-damping*t)*(Math.cos(frequency*t)+(damping-v)/frequency*Math.sin(frequency*t));
   if(s>1)s=1+(s-1)*amount;
   return frame(i===count?1:s)
 });
 return node.animate(keys,{duration:ms,easing:'linear'})
}
export function offsetMotion(node,axis){
 const matrix=getComputedStyle(node).transform;
 if(!matrix||matrix==='none')return 0;
 const value=new DOMMatrixReadOnly(matrix);
 return axis==='x'?value.m41:value.m42
}
export const offset3D=(x,y)=>'translate3d('+x+'px,'+y+'px,0)';
export function shiftTween(n,from,to,axis='x',velocity=0,ms=330){
 if(!n)return;
 n.getAnimations().forEach(a=>a.cancel());
 const tf=v=>axis==='x'?offset3D(v,0):offset3D(0,v),change=to-from;
 n.style.transform=tf(to);
 if(Math.abs(change)>.25)return rebound(n,t=>({transform:tf(from+t*change)}),ms,ms*velocity/change)
}
export function rectAtScreen(node){
 const box=node.getBoundingClientRect(),s=screen.getBoundingClientRect();
 return {x:(box.left+box.width/2-s.left)/screenScale,y:(box.top+box.height/2-s.top)/screenScale,w:box.width/screenScale,h:box.height/screenScale}
}
export function movingItems(root){
 if(!root)return [];
 return $$('.launch:not([inert])>.slot[data-motion],.quickEditor [data-motion]',root)
}
export function readLayout(root=pages.lastElementChild){
 const layout=new Map();
 if(!motion.matches)for(const n of movingItems(root))layout.set(n.dataset.motion,rectAtScreen(n));
 return layout
}
// First / Last / Invert / Play. Read every visible rect before any writes.
// Re-targeting a swap uses presentation coordinates, never the previous goal.
export function settleLayout(before,skip='',held='',root=pages.lastElementChild,velocity=null){
 if(motion.matches||!before?.size)return;
 const pairs=[];
 for(const n of movingItems(root)){
   const key=n.dataset.motion,prev=before.get(key);if(!prev||key===skip)continue;
   pairs.push([n,prev,rectAtScreen(n),key===held])
 }
 for(const [n,old,now,land] of pairs){
   const dx=old.x-now.x,dy=old.y-now.y,distance=dx*dx+dy*dy;
   const content=$('.quickLabel',n);
   const w=constrain(old.w/Math.max(1,now.w),content ? .5 : .78,content?2:1.23),h=constrain(old.h/Math.max(1,now.h),.78,1.22);
   if(distance<.25&&Math.abs(w-1)+Math.abs(h-1)<.01)continue;
   const time=land?355:300;
   const v=land&&velocity&&distance>90?-time*(velocity.x*dx+velocity.y*dy)/distance:0;
   const width=t=>1+(w-1)*(1-t),height=t=>1+(h-1)*(1-t);
   const tween=rebound(n,t=>({transform:offset3D(dx*(1-t),dy*(1-t))+' scale('+width(t)+','+height(t)+')'}),time,v);
   // Moving between a two- and three-column row changes the button's width.
   // Compensate its content so the icon and type never stretch sideways.
   if(content&&Math.abs(w-h)>.01)rebound(content,t=>({transform:'scaleX('+height(t)/width(t)+')'}),time,v);
   if(land&&tween){n.style.zIndex='6';tween.onfinish=tween.oncancel=()=>{n.style.zIndex=''}}
 }
}
export function switchDesktopLayout(before,entering){
 if(motion.matches||view()!=='home')return;
 settleLayout(before);
 const fresh=pages.lastElementChild;
 if(entering)for(const [q,dy] of [['.deskTop',-16],['.deskFoot',18]]){
   const n=$(q,fresh);
   rebound(n,t=>({opacity:constrain(t,0,1),transform:offset3D(0,dy*(1-t))}),310)
 }
}
export function liftItem(g,node,key,root,asButton=false){
 const p=rectAtScreen(node),copy=node.cloneNode(true);
 g.floatKey=key;g.floating=copy;copy.inert=true;copy.setAttribute('aria-hidden','true');
 for(const n of [copy,...$$('[id],[data-act],[data-slot],[data-motion]',copy)]){
   for(const attr of ['id','data-act','data-slot','data-motion'])n.removeAttribute(attr)
 }
 copy.classList.remove('pressed','picked');copy.classList.add(asButton?'quickAir':'float');
 const base=rectAtScreen(root);
 copy.style.cssText=`position:absolute;left:${p.x-p.w/2-base.x+base.w/2}px;top:${p.y-p.h/2-base.y+base.h/2}px;width:${p.w}px;height:${p.h}px;`;
 root.append(copy);node.classList.add('movingOrigin');
 rebound(copy,t=>({transform:'scale('+(1+t*.045)+')'}),225)
}
export function moveHeld(g,dx,dy){
 if(g.floating)g.floating.style.translate=dx+'px '+dy+'px'
}
export function finishHeld(g){
 const old=readLayout();
 if(g.floating){
   old.set(g.floatKey,rectAtScreen(g.floating));g.floating.remove();g.floating=null
 }
 return old
}
export function lastVelocity(g){
 return performance.now()-g.time>90?{x:0,y:0}:{x:g.vx,y:g.vy}
}
export function damp(distance,reach=50,stiffness=.38){
 return Math.sign(distance)*reach*(1-1/(Math.abs(distance)*stiffness/reach+1))
}
// Changing tracks can happen under a held finger (auto-advance or hardware
// keys). Keep the live scene and pointer target; replace only track content.
export function keepDragDuringTrackChange(){
 const g=gesture;
 if(!g||!(g.quickDrag||g.sw?.kind==='emptyHome'||['deskDrag','homeFlip','openQuick','quick'].includes(g.kind)||
     g.kind==='pending'&&(view()==='home'||view()==='quickPrefs'||state.overlay==='quick')))return false;
 const track=current();
 g.trackPaint=renderMark;state.change=0;
 for(const n of $$('.glTitle strong,.quick .bar5 [data-act="now"] b',screen))n.textContent=track.title;
 for(const n of $$('.glTitle span,.quick .bar5 [data-act="now"] small',screen))n.textContent=track.artist;
 for(const n of $$('.glCover .sleeve,.quick .bar5 [data-act="now"] .sleeve',screen))n.outerHTML=cover(track);
 renderStatus();syncPlay();progress(true);
 return true
}
export function finishTrackPaint(g){
 // A completed placement has already painted the current song. Otherwise
 // wait only for this gesture's sheet or grid to settle, never a fixed timer.
 const mark=g.trackPaint;if(mark!==renderMark)return;
 const target=g.kind==='homeFlip'?$('.homePages',g.front):g.node;
 const pending=target?.getAnimations?.().map(a=>a.finished)||[];
 Promise.allSettled(pending).then(()=>{if(mark===renderMark)refreshTrack(0)})
}
export function desktopGrid(page){
 const strip=$('.homePages',page),launch=$('.launch:not([inert])',strip),css=getComputedStyle(launch);
 const box=rectAtScreen(launch),col=parseFloat(css.gridTemplateColumns),row=parseFloat(css.gridTemplateRows);
 return {left:parseFloat(css.paddingLeft),top:box.y-box.h/2+parseFloat(css.paddingTop),
   xStep:col+parseFloat(css.columnGap),yStep:row+parseFloat(css.rowGap)}
}
export function deskTarget(g,x,y){
 const grid=g.grid;
 if(x<0||x>320||y<grid.top-8||y>grid.top+grid.yStep*3+2)return null;
 const column=x<160?0:1,row=constrain(Math.floor((y-grid.top+3.5)/grid.yStep),0,2);
 const at=6*state.flip+row*2+column;
 const next=itemWidth(g.floatKey)===2?rowOf(at):at;
 // Require a few pixels past the boundary before reversing an active swap.
 const prev=g.destination;
 if(prev!=null&&Math.floor(prev/6)===state.flip&&prev!==next){
   if(rowOf(next)===rowOf(prev)&&Math.abs(x-(grid.left+grid.xStep-4))<5)return prev;
   const line=grid.top+Math.max(row,Math.floor(prev%6/2))*grid.yStep-3.5;
   if(rowOf(next)!==rowOf(prev)&&Math.abs(y-line)<5)return prev
 }
 return next
}
export function drawDesktopPreview(g,target){
 const desktop=g.desktop,d=state.desk;
 if(!desktop.isConnected||!d||target===g.destination)return;
 const next=target==null||target===g.from?null:placement(d.draft,g.floatKey,target);
 const layout=next?.slots||d.draft,previous=g.layout||d.draft;
 g.destination=target;g.preview=next;g.layout=layout;
 const old=readLayout(desktop);
 $$('.launch',desktop).forEach((row,p)=>{
   const start=p*6,ids=Array.from({length:6},(_,i)=>start+i);
   if(!ids.some(i=>previous[i]!==layout[i]))return;
   row.innerHTML=ids.map(i=>deskCell(layout,i,d)).join('')
 });
 for(const n of $$('.slot[data-motion]',desktop)){
   if(n.dataset.motion===g.floatKey)n.classList.add('movingOrigin');
   else n.classList.remove('picked')
 }
 // Live clock labels and progress bars also exist inside the drag preview.
 clockTick();progress(true);settleLayout(old,g.floatKey,'',desktop)
}
export function trackDesktop(g,x,y){
 const d=state.desk;if(!d)return;
 if(!g.floating){
   const i=+g.act.split(':')[1],desktop=$('.page:last-child .desktop',pages);
   if(!desktop||!d.draft[i])return;
   const node=$('[data-slot="'+i+'"]',desktop);if(!node)return;
   g.desktop=desktop;g.from=i;g.initialPage=state.flip;g.grid=desktopGrid(desktop);
   desktop.classList.add('draggingItem');liftItem(g,node,d.draft[i],desktop)
 }
 if(!g.desktop.isConnected)return;
 moveHeld(g,x-g.x,y-g.y);
 drawDesktopPreview(g,deskTarget(g,x,y));
 const edge=x>=302?1:x<=18?-1:0;
 if(g.edge===edge)return;
 clearTimeout(g.edgeTimer);g.edge=edge;
 if(edge)g.edgeTimer=setTimeout(()=>{
    if(gesture!==g||!g.desktop.isConnected||!state.desk)return;
    const next=constrain(state.flip+edge,0,$$('.launch',g.desktop).length-1);
    if(next===state.flip)return;
    state.flip=next;positionHome(pages.lastElementChild,true);
    drawDesktopPreview(g,deskTarget(g,g.px,g.py))
 },420)
}
export function settleDesktop(g,valid){
 clearTimeout(g.edgeTimer);
 if(!g.floating)return;
 const old=finishHeld(g);
 if(!state.desk||view()!=='home'||!g.desktop.isConnected)return;
 if(valid&&g.preview&&g.destination!==g.from){
   // Undo should return to the page where the drag began.
   state.flip=g.initialPage;commitPlacement(g.preview)
 }else{
   state.flip=g.initialPage;paint();
   if(valid&&g.destination!=null&&g.destination!==g.from)toast('暂无空间，请先移除一项')
 }
 settleLayout(old,'',g.floatKey,pages.lastElementChild,lastVelocity(g))
}

// Only the five preview tiles change while the finger moves. The saved order
// is updated once on pointerup. A cancelled drag has no observable side effect.

// Allow a second flick to catch the first while the page is still settling.
export function positionHome(n,tween=false,velocity=0){
 const node=$('.homePages',n);if(!node)return;
 const initial=tween?offsetMotion(node,'x'):-320*state.flip;
 node.classList.remove('fingerPaging');
 shiftTween(node,initial,-320*state.flip,'x',velocity,355);
 const wallpaper=$('.desktop>.behind',n);
 if(wallpaper&&wallpaper.style.transform){
   shiftTween(wallpaper,offsetMotion(wallpaper,'x'),0,'x',0,370);wallpaper.style.transform=''
 }
 $$('.launch',node).forEach((x,i)=>x.inert=i!==state.flip);
 $$('.homeDots button',n).forEach((b,i)=>{
   b.classList.toggle('on',state.flip===i);b.setAttribute('aria-pressed',i===state.flip);
   b.style.removeProperty('--dotSize')
 })
}
export function moveHome(g,dx){
 const n=$('.homePages',g.front);if(!n)return;
 if(!g.swipe){
   const wall=$('.desktop>.behind',g.front);
   g.swipe={offset:offsetMotion(n,'x'),wall,wallX:wall?offsetMotion(wall,'x'):0,dots:$$('.homeDots button',g.front)};
   n.classList.add('fingerPaging');
   n.getAnimations().forEach(a=>a.cancel());
   g.swipe.wall?.getAnimations().forEach(a=>a.cancel())
 }
 const pos=g.swipe.offset+dx,limit=-320*(n.children.length-1);
 const x=pos>0?damp(pos):pos<limit?limit+damp(pos-limit):pos;
 g.swipe.x=x;n.style.transform=offset3D(x,0);
 if(motion.matches)return;
 if(g.swipe.wall)g.swipe.wall.style.transform=offset3D(constrain(g.swipe.wallX+dx*.042,-9,9),0);
 g.swipe.dots.forEach((n,i)=>n.style.setProperty('--dotSize',(6+8*Math.max(0,1-Math.abs(-x/320-i)))+'px'))
}
export function endHome(g,dx,velocity=0,valid=true){
 const count=$$('.launch',g.front).length;
 if(!count)return;
 if(valid&&g.swipe){
   const projected=-(g.swipe.x+constrain(velocity,-1.8,1.8)*112)/320;
   let page=Math.round(projected);
   if(Math.abs(dx)>=68&&dx*(g.swipe.x+state.flip*320)>0&&(Math.abs(velocity)<.28||dx*velocity>0))page=state.flip-Math.sign(dx);
   if(Math.abs(velocity)>.47&&Math.abs(dx)>19&&Math.sign(dx)===Math.sign(velocity))page=state.flip-Math.sign(velocity);
   state.flip=constrain(page,Math.max(0,state.flip-1),Math.min(state.flip+1,count-1))
 }
 positionHome(g.front,true,velocity)
}

on('gesture',g=>{
 if(view()!=='quickPrefs'||!g.act.startsWith('editQuick:')||g.x<23)return;
 const edit=$('.quickEditor',g.front),nodes=$$('[data-motion]',edit);
 if(nodes.length!==5)return;
 const from=+g.act.split(':')[1];
 g.quickDrag={edit,from,rects:nodes.map(rectAtScreen),to:from};
 liftItem(g,g.button,cfg.quickKeys[from],g.front,true);return true
});
on('gestureMove',(g,dx,dy)=>{
 const d=g.quickDrag;if(!d||!d.edit.isConnected)return;
 moveHeld(g,dx,dy);
 const x=g.x+dx,y=g.y+dy;
 const over=d.rects.findIndex(r=>Math.abs(x-r.x)<=r.w/2+3&&Math.abs(y-r.y)<=r.h/2+2);
 if(over===d.to||over<0&&d.rects.some(r=>Math.abs(x-r.x)<=r.w/2+7&&Math.abs(y-r.y)<=r.h/2+7))return;
 const next=cfg.quickKeys.slice(),before=readLayout(d.edit);
 d.to=over;
 if(over>=0){next[d.from]=next[over];next[over]=g.floatKey}
 $$('.quickPair',d.edit).forEach(n=>n.remove());
 d.edit.insertAdjacentHTML('beforeend',quickGrid(true,next));
 $$('[data-motion]',d.edit).find(n=>n.dataset.motion===g.floatKey)?.classList.add('movingOrigin');
 settleLayout(before,g.floatKey,'',d.edit)
});
on('gestureEnd',(g,valid)=>{
 const d=g.quickDrag;if(!d)return;
 const old=finishHeld(g);
 if(view()!=='quickPrefs'||!d.edit.isConnected)return;
 if(valid&&d.to>=0&&d.to!==d.from)useQuick(d.to+','+g.floatKey,old,lastVelocity(g));
 else{paint();settleLayout(old,'',g.floatKey,pages.lastElementChild,lastVelocity(g))}
});

