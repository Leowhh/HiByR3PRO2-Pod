/**
 * device/remote.ts
 * 由 legacy/index.html 拆分：原行 8455-8832
 */
import { onHardware, power, showNow, tap } from '@/engine/core/actions';
import { deck4, deckStep4, jumpLetter4, openFlowItem4 } from '@/engine/core/album-deck';
import { signalUse } from '@/engine/core/device-tick';
import { $, $$, constrain, el, fire, layer, mmss, on, pages, screen } from '@/engine/core/dom';
import { gesture, stopFling } from '@/engine/core/gestures';
import { tabs } from '@/engine/core/library';
import { isSpoken } from '@/engine/core/music-model';
import { keep, resume, saved } from '@/engine/core/persistence';
import { elapsed, seek, signature, step, toggle } from '@/engine/core/playback';
import { scopeFolder4 } from '@/engine/core/scan';
import { readLong4, stopLong4 } from '@/engine/core/tickers';
import { toneDirty } from '@/engine/core/tone';
import { homeSlots } from '@/engine/data/home-widgets';
import { slotCount } from '@/engine/data/home';
import { options } from '@/engine/data/options';
import { panelContext4, panelStep4, podViews4, wheelSlot4 } from '@/engine/device/launcher';
import { ipodMode4, renderPod4, setPodVisible4 } from '@/engine/device/pod';
import { openLayer } from '@/engine/overlays/layer';
import { row } from '@/engine/screens/library';
import { flash, keys, root, screenScale, setScreenScale, sizeDeck } from '@/engine/stage/index';
import { cfg, current, scene, state, view } from '@/engine/state/store';
import { extendConfig, register } from '@/engine/ui/extensions';
import { clearToast, toast, volume } from '@/engine/ui/kit';
import { positionHome } from '@/engine/ui/motion-layout';
import { back, closeOverlay, goHome, openDirect, remember } from '@/engine/ui/nav';
import { drawOverlay, paint, progress, syncView } from '@/engine/ui/render';
import { slider } from '@/engine/ui/rows';
import { savePrefs } from '@/engine/core/save';

// The player normally renders the wheel inside the 320 × 480 panel. The test harness can also dock it externally.

export const remote4=el('remote4'),wheel4={drag:null,lit:false,key:'',focus:new Map(),corner:0,guard:0,scroll:0};
export let dialAudio4=null;
export function showDial4(show){
 cfg.showRemote4=show;remote4.hidden=!show;
 wheel4.embedded=show&&cfg.dialPlace4===0;
 const area=wheel4.embedded?screen:el('table');
 if(remote4.parentNode!==area)area.append(remote4);
 screen.classList.toggle('podMode4',!!wheel4.embedded);
 wheel4.lit=show;wheel4.signature=null;remote4.classList.remove('away4');
 if(!show)setPodVisible4(false);
 el('dialToggle4').setAttribute('aria-pressed',show?'true':'false');
 document.body.classList.toggle('remoteOn4',show&&!wheel4.embedded);
 if(!show){resetRemote4();markFocus4(null);endDialSeek4(false);wheel4.lit=false}
 sizeDeck();if(show){if(!state.off&&!state.locked&&!state.overlay&&view()!=='now')focusWheel4();renderPod4()}
}

export function sizeRemote4(box){
 if(remote4.hidden||wheel4.embedded)return;
 const below=box.width<box.height*.82&&box.width<665;
 document.body.classList.toggle('remoteBelow4',below);
 const radius=constrain((below?box.height*.265:Math.min(box.width*.295,box.height*.54)),92,239);
 root.style.setProperty('--disc4',radius+'px');wheel4.below=below;wheel4.diameter=radius
}
export function layoutRemote4(box){
 if(remote4.hidden||wheel4.embedded)return;
 const d=wheel4.diameter;
 const room=wheel4.below?(box.height-d-54)/584:(box.width-d-76)/410;
 setScreenScale(Math.max(.12,Math.min(room,screenScale)));
 root.style.setProperty('--offset4',wheel4.below?(d+32)/2+'px':(d+20)/2+'px')
}
export function rimClick4(){
 if(!cfg.rimClicks4||(!cfg.headClicks4&&(cfg.linked||cfg.output!=='未连接')))return;
 try{
  const ctx=dialAudio4||(dialAudio4=new (window.AudioContext||window.webkitAudioContext)());
  if(ctx.state==='suspended')ctx.resume();
  const t=ctx.currentTime,osc=ctx.createOscillator(),gain=ctx.createGain();
  osc.type='sine';osc.frequency.value=1210;osc.frequency.exponentialRampToValueAtTime(470,t+.011);
  gain.gain.setValueAtTime(.025,t);gain.gain.exponentialRampToValueAtTime(.0001,t+.022);
  osc.connect(gain).connect(ctx.destination);osc.start(t);osc.stop(t+.024)
 }catch{}
}
export function holdPlay4(){
 if(state.off||state.locked)return;

 if(state.overlay==='quick'){
  cfg.wheelBright4=!cfg.wheelBright4;savePrefs();drawOverlay();syncView();toast(cfg.wheelBright4?'转轮控制亮度':'转轮控制音量');return
 }
 tap('holdPlay')
}
export function dialBack4(hold=false){
 
 if(state.off){power();return}
 if(wheel4.seeking){endDialSeek4(false);return}
 if(!hold&&view()==='home'&&!state.locked&&!state.overlay&&current())return showNow();
 if(!hold||state.locked){back();return}
 if(state.overlay)closeOverlay();
 if(cfg.holdBack4===2)return openLayer('quick');
 if(cfg.holdBack4===1||view()==='now'){goHome();return}
 if(['eq','studio'].includes(view())){
  if(view()==='studio'&&toneDirty())return back();
  remember();state.stack.pop()
 }
 showNow();if(view()==='now')paint()
}
export function endDialSeek4(apply){
 if(!wheel4.seeking)return;
 const target=state.scrub;state.scrub=null;wheel4.seeking=false;clearTimeout(wheel4.idle);
 screen.classList.remove('scrubbing');clearToast();
 if(apply&&target!=null)seek(target);
 progress(true);showDialMode4()
}
export function dialSeek4(delta){
 if(!current().len)return;
 wheel4.seeking=true;el('volHUD').classList.remove('shown');
 state.scrub=constrain((state.scrub??elapsed())+delta*(current().len>1800?15:4),0,current().len);
 if(!wheel4.embedded)toast('定位到 '+mmss(state.scrub)+'　按中键确认',null,8200);
 screen.classList.add('scrubbing');progress(true);clearTimeout(wheel4.idle);
 wheel4.idle=setTimeout(()=>endDialSeek4(false),8000);showDialMode4()
}
export function focusKey4(){
 return [state.stack.length,view(),scene().tab,scene().wheelTab5,scene().info?.name,scene().dir4,state.overlay,state.flip].join('~')
}
export function focusables4(){
 const scope=state.overlay?layer:pages.lastElementChild;if(!scope)return [];
 let rows=$$('button[data-act],input[type=range]',scope).filter(n=>{
  if(n.disabled||n.closest('[hidden],[inert],.veil,.toolShade:not(.opened),.under')||n.classList.contains('veil')||!n.offsetWidth||!n.offsetHeight)return false;
  const home=n.closest('.launch');if(home&&home!==$$('.launch',scope)[state.flip])return false;
  return n.tabIndex!==-1
 });
 if(state.overlay){
  const narrow=rows.filter(n=>n.closest('.trayList,.twin4,.stars4,.stars,.ratingStrip')||n.dataset.act==='alsoSource4');
  return narrow.length?narrow:rows
 }
 if(view()==='home'&&!state.desk&&$('.homePages',scope)){
  const keep=new Set();
  return rows.filter(n=>{
   const slot=n.closest('.slot');
   if(!slot)return n.matches('.emptyDesk');
   if(keep.has(slot))return false;keep.add(slot);return true
  })
 }
 if(view()==='apps'&&wheel4.embedded)return rows.filter(n=>n.dataset.act?.startsWith('launch:'));

 if(view()==='library'&&wheel4.embedded&&!scene().wheelTab5){
  const tabs=rows.filter(n=>n.closest('.tabs'));
  return tabs.concat(rows.filter(n=>['favorites','search'].includes(n.dataset.act)))
 }
 const important=rows.filter(n=>n.closest('.scroll,.desktop,.track,.launch,.keyboard,.options4,.lyricList')&&!n.closest('.mini')&&!n.matches('.rowOpt,.more,.kebab,.rowMore,.join,.swiped,.underButton'));
 return important.length?important:rows.filter(n=>!['back','home'].includes(n.dataset.act))
}
export function markFocus4(node,scroll=false){
 const old=$('.dialFocus4',screen);if(old===node)return;
 if(old){old.classList.remove('dialFocus4');$$('.dialText4',old).forEach(n=>{stopLong4(n);n.classList.remove('dialText4')})}
 if(!node)return;
 node.classList.add('dialFocus4');
 const container=node.closest('.scroll,.trayList,.lyricList');
 if(container&&scroll){
  const box=container.getBoundingClientRect(),r=node.getBoundingClientRect();
  if(r.bottom>box.bottom-5||r.top<box.top+5)container.scrollTop+=(r.top+r.bottom-box.top-box.bottom)/2/screenScale
 }
 $$('.oneLine,.title,.trackTitle,.tMain,.prefName,.trayList button span,.rowtext strong,.rowtext small,.link4>span b,.prefRow>span',node).forEach(n=>{
  if(n.scrollWidth<=n.clientWidth+1||n.children.length)return;
  n.classList.add('dialText4');if(!wheel4.embedded)readLong4(n)
 });
 fire('focus4',node)
}
export function focusWheel4(step=0,restore=false){
 let rows=focusables4(),key=focusKey4(),len=rows.length;
 if(!len)return;
 const saved=wheel4.focus.get(key);
 let pos=saved?rows.findIndex(n=>saved.slot?wheelSlot4(n)?.key===saved.slot:n.dataset.act&&n.dataset.act===saved.act):-1;
 if(pos<0)pos=constrain(saved?.i??0,0,len-1);
 const time=performance.now(),canWrap=!['question4','shutting4','leaveTone'].includes(state.overlay);
 if(step){
  const wantsWrap=pos===0&&step<0||pos===len-1&&step>0;
  const home=wheel4.embedded&&!state.overlay&&!state.desk&&view()==='home';
  const next=state.flip+Math.sign(step);
  if(home&&wantsWrap&&next>=0&&next<slotCount(homeSlots())){
   state.flip=next;positionHome(pages.lastElementChild);
   rows=focusables4();key=focusKey4();len=rows.length;
   if(!len){renderPod4(true);return}
   pos=step>0?0:len-1;
   rimClick4();wheel4.end=0;step=0
  }
  const go=step&&(!home||slotCount(homeSlots())===1)&&wantsWrap&&canWrap&&wheel4.end&&time-wheel4.end>285&&wheel4.edge===key;
  const target=go?(step>0?0:len-1):constrain(pos+step,0,len-1);
  wheel4.end=target===0||target===len-1?time:0;wheel4.edge=key;
  if(pos!==target)rimClick4();
  pos=target
 }
 if(restore){
  const frame=screen.getBoundingClientRect(),focus=rows[pos].getBoundingClientRect();
  if(focus.top<frame.top+24*screenScale||focus.bottom>frame.bottom){
   const midpoint=(frame.top+frame.bottom)/2;
   pos=rows.reduce((best,n,i)=>{const r=n.getBoundingClientRect(),gap=Math.abs((r.top+r.bottom)*.5-midpoint);return gap<best.gap?{i,gap}:best},{i:pos,gap:Infinity}).i
  }
 }
 const n=rows[pos];wheel4.focus.delete(key);wheel4.focus.set(key,{i:pos,act:n.dataset.act,slot:wheelSlot4(n)?.key});
 if(wheel4.focus.size>64)wheel4.focus.delete(wheel4.focus.keys().next().value);
 markFocus4(n,!restore);return n
}
export function showDialMode4(){
 if(remote4.hidden)return;
 if(wheel4.embedded)renderPod4();
 el('dialMode4').textContent=state.off?'熄屏 · 音量':state.overlay==='quick'?(cfg.wheelBright4?'转轮 · 亮度':'转轮 · 音量'):state.overlay?'选择操作':wheel4.seeking?'按中键确认':state.locked||view()==='now'?'转轮 · 音量':deck4(scene())?'翻阅唱片':'转轮 · 选择'
}
export function rimTurn4(direction,degrees=0){
 if(state.shutdown||!direction||wheel4.drag?.halt)return;

 const dt=performance.now(),dir=Math.sign(direction);
 if(wheel4.last!==dir||dt-wheel4.at>320){wheel4.start=dt;wheel4.fine=0;wheel4.guard=0}
 signalUse();wheel4.last=dir;wheel4.at=dt;wheel4.lit=true;
 if(state.off&&cfg.guard){
  wheel4.guard+=Math.abs(degrees||rimAngle4());if(wheel4.guard<=240)return
 }
 if(!state.off&&state.overlay==='quick'){
  if(dt-wheel4.pull<210||gesture?.kind==='quick')return;
  if(cfg.wheelBright4){
   const n=$('[data-slider=brightness]',layer);if(!n)return;
   n.value=constrain(cfg.bright+dir*3,10,100);n.dispatchEvent(new Event('input',{bubbles:true}))
  }else volume(cfg.vol+dir,false);
  rimClick4();return
 }

 if(wheel4.seeking){dialSeek4(dir);return}
 if(!state.overlay&&(state.off||state.locked||view()==='now'&&!state.tools)){
  volume(cfg.vol+dir,!state.off);rimClick4();return
 }
 if(!state.overlay&&deck4(scene())){
  if(dt-wheel4.start>760&&cfg.fastFlow&&state.groupItems.length>20)jumpLetter4(dir);else deckStep4(dir);
  rimClick4();renderPod4();return
 }
 if(fire('turn4',dir))return;
 if(cfg.rimFine4&&++wheel4.fine%2)return;
 const focused=$('.dialFocus4',screen);
 if(focused?.matches('input[type=range]')&&focused.dataset.tuning4){
  focused.value=Number(focused.value)+dir*(+focused.step||1);focused.dispatchEvent(new Event('input',{bubbles:true}));return
 }
 const fast=cfg.rimSpeed4&&dt-wheel4.start>300&&focusables4().length>10?dt-wheel4.start>600?3:2:1;
 if(view()==='lyrics')state.lyricUntil=Infinity;
 stopFling();focusWheel4(dir*fast)
}
export function pressCenter4(){
 if(state.off)return power();
 if(state.overlay==='quick')return closeOverlay();
 if(wheel4.seeking)return endDialSeek4(true);
 if(state.locked&&!state.overlay||view()==='search'&&state.kb&&!state.overlay)return;
 if(panelContext4()){
  if(wheel4.embedded&&view()!=='now')panelStep4(-podViews4.indexOf(view()));
  return dialSeek4(0)
 }
 if(!state.overlay&&deck4(scene()))return openFlowItem4();
 const node=focusWheel4();
 if(!node?.isConnected)return;
 if(node.matches('input[type=range]')){
  if(node.dataset.tuning4)delete node.dataset.tuning4;else node.dataset.tuning4='1';
  renderPod4();return
 }
 if(node.dataset.act)tap(node.dataset.act)
}
export function rimAngle4(){return 360/(7*constrain(+cfg.rimSense4,10,200)/50)}
export function resetRemote4(){
 const g=wheel4.drag;if(g){clearTimeout(g.t);clearInterval(g.repeat);g.btn?.classList.remove('down4')}
 wheel4.drag=null;remote4.classList.remove('spinning4')
}
export function rimPolar4(e){
 const r=$('.rim4',remote4).getBoundingClientRect(),x=e.clientX-r.left-r.width/2,y=e.clientY-r.top-r.height/2;
 return [Math.atan2(y,x)*180/Math.PI,Math.hypot(x,y)*2/r.width]
}
export function remoteHold4(g){
 if(wheel4.drag!==g||g.moved||g.halt)return;
 const key=g.key;g.hold=true;wheel4.lit=true;
 if(key==='center'){
  if(state.off)power();
  else if(!state.locked&&!state.overlay){
   endDialSeek4(false);
   const row=$('.dialFocus4',screen),id=row?.closest('.track')?.dataset.song;
   if(id)tap('songmenu:'+id);
   else if(view()==='now')tap(isSpoken(current())?'chapterMenu':'trackmenu');
   else if(row?.dataset.act?.startsWith('walk4:'))scopeFolder4(+row.dataset.act.split(':')[1]);
   else if(row?.dataset.act?.startsWith('group:'))openLayer('groupMenu',state.groupItems[+row.dataset.act.split(':')[1]]);
   else tap('quick')
  }return
 }
 if(key==='back')return dialBack4(true);

 if(key==='play')return holdPlay4();
 if(state.shutdown||state.locked&&cfg.lockKeys)return;
 let i=0;
 const run=()=>{
  if(state.shutdown||state.locked&&cfg.lockKeys)return;
  const v=(key==='prev'?-1:1)*(i++>=6?12:4);
  seek(elapsed()+v);if(!state.off)toast((v<0?'快退 ':'快进 ')+mmss(elapsed()),null,660)
 };
 run();g.repeat=setInterval(run,255)
}
export function rimTap4(k){
 if(!k)return;
 wheel4.lit=true;rimClick4();
 if(k==='center')return pressCenter4();
 
 if(k==='back')return dialBack4();

 endDialSeek4(false);onHardware(k);flash(k)
}
export const discSurface4=$('.rim4',remote4);

export let wheelSwipe4;

// A vertical sweep starting on a quick slider closes the sheet without changing its value.
export let pullRange4=null;

export function pullUpdate4(e,end){
 const g=pullRange4;if(!g||e.pointerId!==g.id)return;
 if(end)pullRange4=null;
 if(!g.node.isConnected||e.type==='pointercancel')return;
 const dx=(e.clientX-g.x)/screenScale,dy=(e.clientY-g.y)/screenScale;
 if(!g.axis&&Math.max(Math.abs(dx),Math.abs(dy))>6)g.axis=Math.abs(dx)>Math.abs(dy)?'x':'y';
 if(g.axis==='y'){if(end&&dy<-30)closeOverlay();return}
 if(g.axis!=='x'&&!end)return;
 const r=g.node.getBoundingClientRect(),f=constrain((e.clientX-r.left)/r.width,0,1);
 g.node.value=+g.node.min+f*(+g.node.max-Number(g.node.min));
 g.node.dispatchEvent(new Event('input',{bubbles:true}))
}

extendConfig({dialStyle4:0,dialPlace4:0,rimSense4:50,holdBack4:0,wheelBright4:false,rimClicks4:false,headClicks4:false,rimSpeed4:true,rimFine4:false});
options.dialStyle4=['随外壳','银白','石墨黑'];
options.holdBack4=['正在播放','回到主屏','快捷控制'];
el('dialToggle4').onclick=()=>ipodMode4();
el('dialMode4').onclick=()=>openDirect('controls');
discSurface4.onpointerdown=e=>{
 const btn=e.target.closest('[data-rim]'),key=btn?.dataset.rim;
 if(e.button!==0)return;
 if(wheel4.drag){
  if(wheel4.drag.key==='center'&&key!=='center')resetRemote4();else if(key==='back')wheel4.drag.halt=true;
  if(wheel4.drag)return
 }
 const [angle,r]=rimPolar4(e);if(r>1.04)return;
 e.preventDefault();signalUse();discSurface4.setPointerCapture(e.pointerId);
 const g=wheel4.drag={key,id:e.pointerId,a:angle,amt:0,total:0,btn};
 btn?.classList.add('down4');
 if(key)g.t=setTimeout(()=>remoteHold4(g),['center','play','back'].includes(key)?520:480)
};
discSurface4.onpointermove=e=>{
 const g=wheel4.drag;if(!g||e.pointerId!==g.id||g.hold||g.halt)return;
 const [angle,r]=rimPolar4(e);if(r<.38)return;
 if(g.key==='center'){g.moved=true;clearTimeout(g.t);return}
 const d=(angle-g.a+540)%360-180;g.a=angle;g.amt+=d;g.total+=Math.abs(d);
 if(g.total>7){g.moved=true;clearTimeout(g.t);g.btn?.classList.remove('down4');remote4.classList.add('spinning4')}
 if(!g.moved)return;
 discSurface4.style.setProperty('--angle4',angle+'deg');
 const step=rimAngle4();
 while(Math.abs(g.amt)>=step){rimTurn4(Math.sign(g.amt),step);g.amt-=Math.sign(g.amt)*step}
};
discSurface4.onpointerup=e=>{
 const g=wheel4.drag;if(!g||g.id!==e.pointerId)return;
 resetRemote4();if(!g.hold&&!g.moved&&!g.halt)rimTap4(g.key)
};
discSurface4.onpointercancel=discSurface4.onlostpointercapture=resetRemote4;
discSurface4.oncontextmenu=e=>e.preventDefault();
discSurface4.onclick=e=>{if(e.detail===0)rimTap4(e.target.closest('[data-rim]')?.dataset.rim)};
discSurface4.addEventListener('wheel',e=>{
 e.preventDefault();const d=e.deltaY||e.deltaX;if(!d)return;
 if(performance.now()-wheel4.st>180||Math.sign(d)!==Math.sign(wheel4.scroll))wheel4.scroll=0;
 wheel4.scroll+=d*(e.deltaMode?32:1);wheel4.st=performance.now();
 if(Math.abs(wheel4.scroll)>20){rimTurn4(Math.sign(wheel4.scroll));wheel4.scroll=0}
},{passive:false});
window.addEventListener('blur',resetRemote4);
screen.addEventListener('pointerdown',e=>{
 if(remote4.hidden||remote4.contains(e.target))return;
 if(wheel4.seeking)endDialSeek4(false);
 wheelSwipe4={x:e.clientX,y:e.clientY,lit:wheel4.lit};
 wheel4.lit=false;markFocus4(null);clearTimeout(wheel4.restore);
 const n=e.target.closest('button[data-act]');
 if(n){const i=focusables4().indexOf(n);if(i>=0)wheel4.focus.set(focusKey4(),{i,act:n.dataset.act})}
},{capture:true});
screen.addEventListener('pointerup',e=>{
 if(!wheelSwipe4||remote4.hidden||remote4.contains(e.target))return;
 const {x,y,lit}=wheelSwipe4;wheelSwipe4=null;
 if(lit&&Math.abs(e.clientY-y)>35&&Math.abs(e.clientX-x)<40)wheel4.restore=setTimeout(()=>{
  if(!gesture&&!remote4.hidden&&!state.off&&!state.locked&&!state.overlay&&view()!=='now'){
   wheel4.lit=true;focusWheel4(0,true)
  }
 },380)
},{capture:true});
document.addEventListener('keydown',e=>{
 if(remote4.hidden||el('help').open||e.target.matches('input,textarea,select')||e.ctrlKey||e.metaKey)return;
 if(e.key==='Escape'&&wheel4.seeking){e.preventDefault();e.stopImmediatePropagation();endDialSeek4(false)}
 if(e.key==='Backspace'){
  e.preventDefault();if(e.repeat)return;
  if(wheel4.drag&&performance.now()-wheel4.back<350){wheel4.drag.halt=true;clearTimeout(wheel4.drag.t);clearInterval(wheel4.drag.repeat)}
  else rimTap4('back');wheel4.back=performance.now()
 }
},true);
on('sync',()=>{
 if(state.overlay==='quick'&&wheel4.overlay!=='quick')wheel4.pull=performance.now();
 wheel4.overlay=state.overlay;showDialMode4();
 if(remote4.hidden||!wheel4.lit||state.off)return;
 if(!state.overlay&&(state.locked||view()==='now'||wheel4.embedded&&panelContext4()||deck4(scene()))||state.overlay==='quick')return;
 if(!$('.dialFocus4',state.overlay?layer:pages.lastElementChild))focusWheel4()
});
on('leave',()=>endDialSeek4(false));
on('leavingTrack',()=>endDialSeek4(false));
register('startPod4',()=>{
 if(wheel4.embedded){showDial4(false);paint();return}
 goHome();cfg.dialPlace4=0;showDial4(true)
});
on('option',k=>{if(k==='dialStyle4'&&wheel4.embedded)renderPod4(true)});
on('ready',()=>{cfg.showRemote4=false;cfg.dialPlace4=0;delete cfg.oneScrub4});
screen.addEventListener('input',e=>{
 if(e.target.dataset.slider==='rimSense4'){cfg.rimSense4=+e.target.value;savePrefs();$$('[data-val=rimSense4]',screen).forEach(n=>n.textContent=cfg.rimSense4)}
});
screen.addEventListener('pointerdown',e=>{
 const node=e.target.closest('.quick input[type=range]');if(!node||state.overlay!=='quick')return;
 e.preventDefault();e.stopImmediatePropagation();node.setPointerCapture(e.pointerId);
 pullRange4={node,id:e.pointerId,x:e.clientX,y:e.clientY}
},true);
for(const type of ['pointerup','pointercancel','pointermove'])screen.addEventListener(type,e=>pullUpdate4(e,type!=='pointermove'),true);

