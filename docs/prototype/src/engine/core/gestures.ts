/**
 * core/gestures.ts
 * 由 legacy/index.html 拆分：原行 4842-5191
 */
import { showNow, tap, unlock } from '@/engine/core/actions';
import { updateSound } from '@/engine/core/audio-engine';
import { $, $$, constrain, curves, el, esc, fire, layer, mmss, motion, pages, screen, statusBar } from '@/engine/core/dom';
import { isSpoken } from '@/engine/core/music-model';
import { pinKeys } from '@/engine/core/pins';
import { elapsed, nextInLine, seek, step, toggle } from '@/engine/core/playback';
import { beginCurve, dragCurve, toneDirty } from '@/engine/core/tone';
import { launches } from '@/engine/data/home';
import { timedText } from '@/engine/data/tone-presets';
import { openLayer, setTools } from '@/engine/overlays/layer';
import { moveQueueItem } from '@/engine/overlays/queue';
import { grabQuick, releaseQuick, slideQuick } from '@/engine/overlays/quick-sheet';
import { beginDesktop } from '@/engine/screens/desktop';
import { updateBand } from '@/engine/screens/eq';
import { beginFlow, endFlow, moveFlow, positionFlow, shiftFlow } from '@/engine/screens/flow';
import { rail, row } from '@/engine/screens/library';
import { lineAt, manualLyric } from '@/engine/screens/lyrics';
import { bare, screenScale, showScreen } from '@/engine/stage/index';
import { cfg, current, scene, state, view, whenever } from '@/engine/state/store';
import { anim, toast } from '@/engine/ui/kit';
import { swBegin, swEdge, switcherGesture, switcherOpen } from '@/engine/ui/app-switcher';
import { endHome, finishTrackPaint, moveHome, positionHome, settleDesktop, trackDesktop } from '@/engine/ui/motion-layout';
import { back, backStack, closeOverlay, goHome, remember } from '@/engine/ui/nav';
import { bindPage, createPage, paint, progress, syncView } from '@/engine/ui/render';

// Gesture arbitration is exclusive. All distances below use the same 320 × 480 coordinate system.
export let gesture=null,flingId=0,bubbleTimer,draggingIndex=0,settleRail=0;
export function localPoint(e){
  const r=screen.getBoundingClientRect();
  return {x:(e.clientX-r.left)*320/r.width,y:(e.clientY-r.top)*480/r.height}
}
export function signalIndex(rail,index){
  const items=$$('span',rail);
  if(!items.length)return;
  draggingIndex=constrain(index,0,items.length-1);
  const letter=items[draggingIndex].textContent;
  rail.setAttribute('aria-valuenow',draggingIndex+1);
  rail.setAttribute('aria-valuetext',letter);
  items.forEach((n,i)=>n.classList.toggle('on',i===draggingIndex));
  const list=rail.previousElementSibling;
  const target=$('[data-initial="'+letter+'"]',list);
  if(!target)return;
  list.scrollTop=target.offsetTop;
  const title=$('strong',target)?.textContent||'';
  el('bubble').innerHTML=`<b>${esc(title.match(/^[\u4E00-\u9FFF]/)?.[0]||letter)}</b><small>${esc(letter+' · '+title)}</small>`;
  el('bubble').classList.add('shown');rail.classList.add('scanning');
  clearTimeout(bubbleTimer);clearTimeout(settleRail);
}
export function moveRail(g,y){
  const r=g.rail.firstElementChild.getBoundingClientRect(),sy=screen.getBoundingClientRect().top;
  signalIndex(g.rail,Math.floor((y*screenScale+sy-r.top)/r.height))
}
export function hideBubble(){
  bubbleTimer=setTimeout(()=>el('bubble').classList.remove('shown'),330);
  settleRail=setTimeout(()=>{$$('.rail,.rail span').forEach(n=>n.classList.remove('on','scanning'))},300)
}
export function stopFling(){
  const running=!!flingId;
  if(running)cancelAnimationFrame(flingId);
  flingId=0;return running;
}
export function fling(box,speed){
  stopFling();
  if(!box||motion.matches||Math.abs(speed)<.09)return;
  let t0=performance.now(),s=constrain(speed,-2.7,2.7),pos=box.scrollTop;
  function frame(time){
    const ms=constrain(time-t0,1,34);t0=time;
    s*=Math.exp(-ms/(box.classList.contains('trayList')?97:190));pos+=s*ms;box.scrollTop=pos;
    if(!box.isConnected||pos<0||pos>box.scrollHeight-box.clientHeight||Math.abs(s)<.025){flingId=0;return}
    flingId=requestAnimationFrame(frame);
  }
  flingId=requestAnimationFrame(frame)
}
export function moveDeck(dx){
  const n=$('.page:last-child .strip',pages);if(!n)return;
  const val=constrain(dx,-246,246);
  n.style.setProperty('--dx',val+'px');
  $$('.record .sleeve',n).forEach((item,k)=>{
    const d=Math.min(1,Math.abs(k-1+val/238));item.style.opacity=1-d*.52;item.style.transform='scale('+(1-.125*d)+')'
  })
}
// Generate the revealed page against its own scope. Aborting restores all data bindings.
export function scopeSnapshot(){
  return {stack:state.stack,filtered:state.filtered,groupItems:state.groupItems,lines:state.lines,orderEdit:state.orderEdit}
}
export function moveBack(g,dx){
  if(!g.rear){
    const target=backStack();
    if(!g.front.isConnected||!target)return;
    const live=scopeSnapshot();
    state.stack=target;state.orderEdit=false;
    try{
      const prev=createPage();
      prev.classList.add('under');prev.inert=true;
      pages.prepend(prev);
      if(view()==='flow')positionFlow(prev);
      if(view()==='home')positionHome(prev);
      const list=$('.scroll',prev);if(list)list.scrollTop=scene().y||0;
      g.rear=prev;g.scope=scopeSnapshot();
    }finally{Object.assign(state,live)}
  }
  const distance=constrain(dx,0,320);
  g.front.style.transform='translateX('+distance+'px)';
  g.front.style.borderRadius=Math.min(16,distance*.07)+'px';
  g.front.style.boxShadow='-7px 0 26px #0004';
  g.rear.style.transform='translateX('+(distance-320)*.25+'px)';
  g.rear.style.opacity=.52+.48*distance/320
}
export function endBack(g,commit,velocity=0){
  if(!g.rear||!g.front.isConnected||!g.rear.isConnected)return;
  const front=g.front,rear=g.rear;
  if(commit){
    remember();Object.assign(state,g.scope);front.inert=true;
    rear.classList.remove('under');rear.inert=false;
  }
  // 松手后按速度决定时长：快速甩出更短，缓慢放手更从容；曲线统一使用 iOS 式退场/归位。
  const ms=commit?Math.round(constrain(300-Math.abs(velocity)*70,190,300)):240;
  const a=anim(front,[{transform:front.style.transform},{transform:commit?'translateX(320px)':'none'}],ms,curves.exit);
  const b=anim(rear,[{transform:rear.style.transform,opacity:rear.style.opacity},{transform:commit?'none':'translateX(-80px)',opacity:commit?1:.52}],ms,curves.standard);
  const done=()=>{
    if(finishBack===done)finishBack=null;
    else return;
    if(!front.isConnected||!rear.isConnected)return;
    if(commit){front.remove();rear.style.cssText='';bindPage(rear);syncView()}
    else{rear.remove();front.style.cssText=''}
  };
  finishBack=done;
  if(a)a.onfinish=done;else done()
}
export function resetShift(g){
  if(!g.node)return;
  anim(g.node,[{transform:g.node.style.transform},{transform:'none'}],200);g.node.style.transform='';
  if(g.row)setTimeout(()=>g.row.classList.remove('sliding'),200)
}
export function adjustSeek(g,x,y){
  const ratio=g.y-y>102?.05:g.y-y>42?.2:1;
  if(g.baseX==null){
    g.baseX=g.x;g.baseSeek=constrain((g.x-20)/280,0,1)*current().len;g.ratio=1;
  }
  if(ratio!==g.ratio){
    g.baseX=g.px;g.baseSeek=state.scrub;g.ratio=ratio;
  }
  state.scrub=constrain(g.baseSeek+(x-g.baseX)*current().len/280*ratio,0,current().len);
  const n=$('.page:last-child .precision',screen);
  if(n){
    n.querySelector('b').textContent=mmss(state.scrub);
    n.querySelector('span').textContent=ratio===1?'向上移，精细定位':ratio===.2?'精细定位 · 1/5 速':'精细定位 · 1/20 速';
    const lines=timedText(current());n.querySelector('small').textContent=lines[lineAt(lines,state.scrub)]?.text||'松开跳到此处';
  }
  screen.classList.add('scrubbing');progress(true);
}
export function editFader(g,y,commit){
  const rect=$('.fader',g.area).getBoundingClientRect(),top=screen.getBoundingClientRect().top;
  const value=12-24*(y*screenScale+top-rect.top)/rect.height;
  updateBand(+g.area.dataset.band,value,commit)
}
export function startHold(g){
  const btn=g.act;
  if(g.held||g.kind!=='pending'||gesture!==g)return;
  let action=null;
  if(fire('hold',g.button,g)){g.held=true;g.button?.classList.remove('pressed');return}
  if(bare()&&(g.zone==='grip'||g.button?.id==='status')){
    g.held=true;showScreen(false);return
  }
  if(view()==='home'&&!state.overlay&&!state.desk&&g.y>27&&g.y<460){
    const item=g.button?.closest('[data-slot]');
    const idx=item?+item.dataset.slot:null;beginDesktop(idx);
    if(idx!=null){g.act='slotPick:'+idx;g.front=pages.lastElementChild;g.button=$('[data-act="'+g.act+'"]',g.front);g.freshHold=true}
    else g.held=true;
    return
  }
  else if(view()==='library'&&btn?.startsWith('tab:'))action='pinEntry:'+(btn==='tab:songs'?'library':btn.slice(4));
  else if(view()==='library'&&['favorites','search','flow'].includes(btn))action='pinEntry:'+btn;
  else if(g.button?.matches('.prefRow')&&Object.hasOwn(launches,pinKeys[btn]||btn))action='pinEntry:'+(pinKeys[btn]||btn);
  else if(g.act==='flowopen')action='flowOpts';
  else if(g.row)action='songmenu:'+g.row.dataset.song;
  else if(btn==='voiceQuick')action='voicing';
  else if(btn==='tools')action='trackmenu';
  else if(btn==='play')action='holdPlay';
  else if(btn.startsWith('line:'))action=btn;
  else if(btn==='favorite')action='rate:'+state.cur;
  else if(btn.startsWith('group:'))action='groupmenu:'+btn.split(':')[1];
  else if(btn==='now')action='queue';
  else if(btn==='lyrics')action='biglyrics';
  if(!action)return;
  g.held=true;g.button?.classList.remove('pressed');tap(action)
}
export let finishBack=null;
export function down(e){
  if(!e.isPrimary||gesture||e.button!==0||state.off)return;
  if(finishBack)finishBack();
  const node=e.target;
  if(!node.isConnected||node.closest('input:not([data-slider^="eq"]),textarea,select,video,audio,[data-native]'))return;
  const area=node.closest('[data-touch]'),zone=area?.dataset.touch;
  const btn=node.closest('[data-act]'),act=btn?.dataset.act||'';
  const {x,y}=localPoint(e);
  if(zone==='scroll'||zone==='lyrics')e.preventDefault();
  const stop=stopFling();
  const box=node.closest('.scroll,.snap,.trayList'),row=node.closest('.track');
  const g={id:e.pointerId,x,y,px:x,py:y,start:performance.now(),time:performance.now(),vx:0,vy:0,button:btn,act,zone,area,box,row,
    top:box?.scrollTop||0,kind:'pending',front:pages.lastElementChild,held:false,stopped:stop&&!!box};
  gesture=g;
  if(zone==='flow')beginFlow(g);
  try{screen.setPointerCapture(g.id)}catch{}

  if(zone==='curve'){g.kind='curve';beginCurve(g,x,y)}
  else if(zone==='seek'){g.kind='seek';adjustSeek(g,x,y)}
  else if(zone==='rail'){g.kind='rail';g.rail=area;moveRail(g,y)}
  else if(zone==='band'){g.kind='band';g.oldGains=cfg.gains.slice();g.oldEq=cfg.eqOn;g.oldPeq=cfg.peqOn;editFader(g,y,false)}
  else if(zone==='wheel'){box.style.scrollSnapType='none'}
  else if((state.overlay==='quick'&&['flip:bt','flip:net','now','play','voiceQuick','settings','quickGain','output','prefFlag:statusLed','prefFlag:fadeEdges'].includes(act))||(!state.locked&&!state.overlay&&!g.stopped)||(bare()&&btn===statusBar)){
    g.hold=setTimeout(()=>startHold(g),475)
  }
}
export function whichGesture(g,dx,dy){
  // 后台卡片层接管全部拖动，避免与左右翻页、封面流等内置判定互相抢手势。
  if(switcherOpen())return switcherGesture(g,dx,dy,Math.abs(dx)>Math.abs(dy)*1.12)?'module':'none';
  const horizontal=Math.abs(dx)>Math.abs(dy)*1.12;
  if(state.locked)return cfg.lockSlide===0&&dy<0&&!horizontal?'unlock':'none';
  if(state.overlay){
    // Capture either direction so a small initial tug cannot lock out a reversal.
    if(g.zone==='quick'&&(!horizontal||g.button?.classList.contains('sheetClose')))return 'quick';
    if(g.zone==='tray'&&g.box&&!horizontal&&(g.top>1||dy<0))return 'scroll';
    if(g.zone==='tray'&&dy>0)return 'tray';
    return 'none'
  }
  if(state.desk&&view()==='home'){
    if(g.act.startsWith('slotPick:')&&state.desk.draft[+g.act.split(':')[1]]!=null)return 'deskDrag';
    return horizontal?'homeFlip':'none'
  }
  if(cfg.cornerQuick&&g.y>=458&&(g.x<83||g.x>237)&&dy<0&&!horizontal&&!['wheel','reorder','band','seek'].includes(g.zone)){
    g.fromBelow=true;return 'openQuick'
  }
  if(swBegin(g,dx,dy)||fire('gesture',g,dx,dy,horizontal))return 'module';
  if(g.zone==='wheel')return 'wheel';
  if(g.zone==='reorder'){g.idx=state.list.indexOf(g.row.dataset.song);g.node=g.row;g.row.classList.add('held');return 'reorder'}
  if(g.y<=28&&dy>0&&!horizontal)return 'openQuick';
  if(g.y>=462&&dy<0&&!horizontal&&view()!=='home')return 'home';
  if(horizontal&&dx>0&&(g.x<23||(!['sleeves','mini','flow'].includes(g.zone)&&view()!=='home'))&&backStack())return 'back';
  if(g.zone==='sleeves'){
    if(horizontal&&view()==='artView')return 'miniSkip';
    if(horizontal)return 'record';
    if(dy<0)return 'lyrics';return backStack()?'dismiss':'none'
  }
  if(g.zone==='mini'){
    if(horizontal)return 'miniSkip';
    if(dy<0)return 'lift'
  }
  if(g.row&&horizontal&&dx<0)return 'row';
  if(view()==='home'&&!horizontal&&dy<0)return 'appsUp';
  if(view()==='apps'&&!horizontal&&dy>0&&g.top===0)return 'dismiss';
  if(view()==='home'&&horizontal)return 'homeFlip';
  if(g.zone==='flow'&&horizontal)return 'flow';
  if(g.box&&!horizontal)return 'scroll';
  if(view()==='now'&&!horizontal&&dy<0)return isSpoken(current())?'none':'lyrics';
  if(!horizontal&&dy>0&&(view()==='now'||(g.y<88&&['lyrics','queue'].includes(view())))&&backStack())return 'dismiss';
  return 'none'
}
export function move(g,p){
  const {x,y}=p,dx=x-g.x,dy=y-g.y,now=performance.now(),dt=Math.max(2,now-g.time);
  if(g.held)return;
  if(g.kind==='pending'){
    if(Math.hypot(dx,dy)<(swEdge(g)&&!switcherOpen()?3:7))return;
    clearTimeout(g.hold);g.kind=whichGesture(g,dx,dy);
    if(g.kind==='back'&&state.tools){state.tools=false;setTools()}
    if(g.kind==='row'){g.row.classList.add('sliding');g.node=$('.rowfront',g.row)}
    if(g.kind==='unlock')g.node=$('.lockView',layer);
    if(g.kind==='tray')g.node=g.area;
    if(g.kind==='dismiss'||g.kind==='home'||g.kind==='lyrics')g.node=g.front;
    if(g.kind==='wheel')g.box.style.scrollSnapType='none';
    if(g.kind==='openQuick'||g.kind==='quick')grabQuick(g);
    if(g.kind==='record'){state.tools=false;setTools()}
  }
  switch(g.kind){
    case 'curve':dragCurve(g,x,y);break;
    case 'deskDrag':trackDesktop(g,x,y);break;
    case 'record':
      if(cfg.layout===0)moveDeck(dx);
      else{g.node=$('.flatCover button',g.front);if(g.node)g.node.style.transform='translateX('+(dx*.55)+'px)'}
      break;
    case 'reorder':{
      const delta=dy+g.box.scrollTop-g.top;
      g.row.style.transform='translateY('+delta+'px)';
      g.to=constrain(Math.round(g.idx+delta/62),0,state.list.length-1);
      const yr=g.box.getBoundingClientRect(),pointY=screen.getBoundingClientRect().top+y*screenScale;
      if(pointY<yr.top+30)g.box.scrollTop-=10;if(pointY>yr.bottom-30)g.box.scrollTop+=10;
      $$('.track',g.box).forEach((n,i)=>{if(i!==g.idx)n.style.transform='translateY('+(i>=g.to&&i<g.idx?62:i<=g.to&&i>g.idx?-62:0)+'px)'});
      break}
    case 'back':moveBack(g,dx);break;
    case 'row':g.node.style.transform='translateX('+constrain(dx,-110,0)+'px)';break;
    case 'scroll':case 'wheel':
      if(g.zone==='lyrics')manualLyric();g.box.scrollTop=g.top-dy;break;
    case 'rail':moveRail(g,y);break;
    case 'seek':adjustSeek(g,x,y);break;
    case 'band':editFader(g,y,false);break;
    case 'tray':case 'unlock':case 'home':case 'dismiss':case 'lyrics':
      if(g.node)g.node.style.transform='translateY('+(g.kind==='home'||g.kind==='lyrics'?dy*.23:g.kind==='dismiss'?Math.max(0,dy*.58):g.kind==='tray'?Math.max(0,dy):Math.min(0,dy))+'px)';break;
    case 'quick':case 'openQuick':slideQuick(g,dy);break;
    case 'flow':if(typeof moveFlow==='function')moveFlow(g,dx);break;
    case 'module':fire('gestureMove',g,dx,dy);break;
    case 'homeFlip':if(typeof moveHome==='function')moveHome(g,dx);break;
  }
  if(x!==g.px||y!==g.py){
    g.vx=dt>90?0:(x-g.px)/dt*.65+.35*g.vx;g.vy=dt>90?0:(y-g.py)/dt*.65+.35*g.vy;
    g.time=now;g.px=x;g.py=y;
  }
}
export function up(e,cancel=false){
  const g=gesture;if(!g||g.id!==e.pointerId)return;
  clearTimeout(g.hold);
  if(!cancel&&!g.held&&e.type==='pointerup')move(g,localPoint(e));
  gesture=null;
  if(screen.hasPointerCapture(g.id))screen.releasePointerCapture(g.id);
  const dx=g.px-g.x,dy=g.py-g.y;
  const valid=!cancel&&!g.held;
  if(g.flowInterrupted&&g.kind!=='flow')endFlow(g,0,false);
  const recent=performance.now()-g.time<90,vy=recent?g.vy:0,vx=recent?g.vx:0;
  const sx=valid&&(Math.abs(dx)>56||(Math.abs(vx)>.47&&Math.abs(dx)>19));
  const sy=valid&&(Math.abs(dy)>49||(Math.abs(vy)>.4&&Math.abs(dy)>17));
  if(g.zone==='wheel'&&g.box)g.box.style.scrollSnapType='';
  switch(g.kind){
    case 'pending':if(valid&&!g.stopped&&!g.freshHold&&(!g.button||g.button.isConnected)&&(g.front===pages.lastElementChild||g.button?.closest('#layer')||g.button?.closest('#switcher')))tap(g.act.startsWith('line:')?'biglyrics':g.act);break;
    case 'curve':if(view()==='studio'){if(!valid)scene().draft=g.snapshot;paint();if(scene().monitor)updateSound()}break;
    case 'deskDrag':settleDesktop(g,valid);break;
    case 'seek':{
      const value=state.scrub;state.scrub=null;screen.classList.remove('scrubbing');
      if(valid&&value!==null)seek(value);else progress(true);break}
    case 'rail':hideBubble();break;
    case 'band':if(valid)editFader(g,g.py,true);else{cfg.gains=g.oldGains;cfg.eqOn=g.oldEq;cfg.peqOn=g.oldPeq;updateSound();paint()}break;
    case 'reorder':if(valid&&g.to!==g.idx)moveQueueItem(g.idx,g.to);else paint();break;
    case 'record':if(g.node)resetShift(g);if(sx){state.change=dx;step(dx<0?1:-1)}else{
      const strip=$('.page:last-child .strip',pages);anim(strip,[{transform:'translateX('+dx+'px)'},{transform:'none'}],175);moveDeck(0)
    }break;
    case 'back':{const take=valid&&dx>0&&(dx>86||vx>.45&&dx>24);
      if(take&&view()==='studio'&&toneDirty()){endBack(g,false,vx);openLayer('leaveTone')}
      else{if(take&&view()==='studio'){scene().monitor=false;updateSound()}endBack(g,take,vx)}break}
    case 'row':if(valid&&dx<-63&&g.row.dataset.song!==state.cur)nextInLine(g.row.dataset.song);
      else{resetShift(g);if(dx<-63)toast('正在播放这首歌')}break;
    case 'wheel':g.box.scrollTo({top:Math.round((g.top-dy-vy*98)/46)*46,behavior:motion.matches?'instant':'smooth'});break;
    case 'scroll':if(valid)fling(g.box,-vy);break;
    case 'unlock':if(sy&&dy<0)unlock();else resetShift(g);break;
    case 'home':case 'dismiss':case 'lyrics':resetShift(g);
      if(sy){if(g.kind==='home'&&dy<0)goHome();if(g.kind==='dismiss'&&dy>0)back('down');if(g.kind==='lyrics'&&dy<0)tap('lyrics')}break;
    case 'tray':if(sy)closeOverlay();else resetShift(g);break;
    case 'quick':case 'openQuick':releaseQuick(g,valid,vy);break;
    case 'miniSkip':if(sx)step(dx<0?1:-1);break;
    case 'lift':if(sy)showNow();break;
    case 'flow':if(typeof endFlow==='function')endFlow(g,vx,valid);break;
    case 'module':fire('gestureEnd',g,valid,dx,dy,sx,sy);break;
    case 'appsUp':if(sy&&dy<0)tap('apps');break;
    case 'homeFlip':endHome(g,dx,vx,valid);break;
  }
  if(g.trackPaint!=null)finishTrackPaint(g)
}

screen.addEventListener('pointerdown',down);
// 拖动期间指针捕获可能被浏览器收回（鼠标拖动、指针离开屏幕、页面节点重建）。
// 移动与结束统一挂在 window 上，只要 pointerId 匹配就继续跟踪，不依赖捕获是否还在。
// 只在 #screen 上监听会被重复触发，因此这里不再保留 screen 级的 move/up。
window.addEventListener('pointermove',e=>{if(gesture&&gesture.id===e.pointerId)move(gesture,localPoint(e))});
window.addEventListener('pointerup',e=>{if(gesture&&gesture.id===e.pointerId)up(e)});
window.addEventListener('pointercancel',e=>{if(gesture&&gesture.id===e.pointerId)up(e,true)});
screen.addEventListener('contextmenu',e=>e.preventDefault());
screen.addEventListener('dragstart',e=>e.preventDefault());
screen.addEventListener('click',e=>{
  if(e.detail===0&&!e.target.matches('input')){const b=e.target.closest('[data-act]');if(b)tap(b.dataset.act)}
});
screen.addEventListener('wheel',e=>{
  stopFling();
  if(e.target.closest('.lyricList'))manualLyric();
  if(e.target.closest('.flipArea')){
    e.preventDefault();if(!state.lastFlowWheel||whenever()-state.lastFlowWheel>.18){shiftFlow(Math.sign(e.deltaX||e.deltaY));state.lastFlowWheel=whenever()}
  }
  if(e.target.closest('.rail')){e.preventDefault();$('.libraryList',pages).scrollTop+=e.deltaY}
},{passive:false});
screen.addEventListener('keydown',e=>{
  const b=e.target;
  if(!['ArrowLeft','ArrowRight','ArrowUp','ArrowDown','Home','End'].includes(e.key))return;
  const direction=['ArrowLeft','ArrowUp'].includes(e.key)?-1:1;
  if(b.matches('.seek'))seek(e.key==='Home'?0:e.key==='End'?current().len-2:elapsed()+direction*5);
  else if(b.matches('.rail')){signalIndex(b,draggingIndex+direction);hideBubble()}
  else if(b.matches('.snap'))b.scrollTop+=direction*46;
  else return;
  e.preventDefault();e.stopPropagation();
});

