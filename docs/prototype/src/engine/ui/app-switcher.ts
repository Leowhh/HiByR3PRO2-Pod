/**
 * Lyra OS · 底边手势和最近应用。所有距离都以 320 × 480 为准。
 * 跟手时用 pan、shrink 排列等大的应用预览。松手确认后 lift 从 0 到 1，
 * 过渡到由 index 决定的堆叠。home 单独控制收向桌面图标的过程。
 */
import { $, $$, constrain, el, motion, on, pages, screen, statusBar } from '@/engine/core/dom';
import { homeApps, launches } from '@/engine/data/home';
import { pageHome, tileGlyph } from '@/engine/data/home-widgets';
import { scene, state, view } from '@/engine/state/store';
import { anim } from '@/engine/ui/kit';
import { damp, lastVelocity, positionHome, rebound } from '@/engine/ui/motion-layout';
import { remember } from '@/engine/ui/nav';
import { pageTween, paint, saveScroll, syncView } from '@/engine/ui/render';

const SW_MAX=6, SW_TRAVEL=208, SW_LIFT=148;
const SW_SCALE=216/320, SW_CENTER=160*(1-SW_SCALE);
const SW_GAP=28, SW_SPREAD=160, SW_SHRINK=.025;
const SW_SEAM=12, SW_DEEP=192, SW_MIN_SCALE=.26;
const swUnit=n=>constrain(n,0,1);
const swMix=(a,b,p)=>a+(b-a)*p;
const SW_HOME_MS=420;
const SW_HOME_COMPRESS=.065, SW_HOME_HALF=54;
function swEase(from,to,value){
 const t=swUnit((value-from)/(to-from));
 return t*t*(3-2*t)
}
export const recents=[];
let sw=null, swQuick=null, swPendingLaunch=null;

export function switcherOpen(){return !!sw?.open}

// 设置的子页、音乐的专辑详情等属于原应用，打开详情不会额外占一张卡。
function swApp(id){
 if(['home','homeCatalog','apps'].includes(id))return null;
 if(['library','group','flow','flowSet','search','favorites','shelf','ratings','statsPage','era4'].includes(id))return 'music';
 if(['now','lyrics','info','queue','artView','chapters4'].includes(id))return 'now';
 if(['fileManager','fmTarget','local'].includes(id))return 'fileManager';
 if(['clock','sleep','clockZones'].includes(id))return 'clock';
 if(['audiobook','podcast','spoken'].includes(id))return 'audiobook';
 if(['eq','myEQ','studio','voicing','sound','graphic','spatial','channel4','eqBank4'].includes(id))return 'eq';
 return 'settings'
}

// 从当前桌面页量取图标。相对桌面本身换算，抵消机身缩放和背景放大。
function swHomeTarget(home,key){
 const row=$('.launch:not([inert])',home);
 if(!row)return null;
 const icon=key==='glCover'?$('.glCover .sleeve',row)
  :$$('.homeIcon',row).find(n=>n.dataset.act==='launch:'+key)?.querySelector('.glyph');
 if(!icon)return null;
 const r=icon.getBoundingClientRect(),b=home.getBoundingClientRect();
 if(!b.width||!b.height||!r.width)return null;
 const x=(r.left+r.width/2-b.left)*320/b.width,y=(r.top+r.height/2-b.top)*480/b.height;
 return {icon,x,y,scale:r.width/b.width,radius:key==='glCover'?48:94,
  alpha:Number(getComputedStyle(icon.parentElement).opacity)}
}
export function swConsumeLaunch(old){
 const key=swPendingLaunch;
 swPendingLaunch=null;
 if(!key||!old?.classList.contains('homePage')||view()==='home')return null;
 // 快捷方式也能打开同一个应用。随路由保留入口，不能把旧坐标带到另一页。
 Object.assign(state.stack[0],{homeSource:key,homeApp:swApp(view())});
 return swHomeTarget(old,key)
}
function swFace(target){
 const face=target.icon.cloneNode(true);
 face.classList.add('swFace');face.inert=true;face.setAttribute('aria-hidden','true');
 face.style.borderRadius=target.radius+'px';
 return face
}
// h=1 为图标，h=0 为应用。先让下层窗口完全遮住桌面，再淡出上层图标。
// 收回时沿原路反向交接。文字只在窗口变成方形的短时间内柔化。
function swWindow(target,h,rounding){
 const square=swEase(.24,.73,h);
 return {
  clipPath:'inset('+80*square+'px 0px round '+swMix(34*rounding,target.radius,square)+'px)',
  opacity:1-swEase(.9,1,h),
  filter:'blur('+5*swEase(.54,.88,h)+'px)'
 }
}
const swIconOpacity=h=>swEase(.54,.9,h);
export function swAnimateLaunch(old,fresh,target){
 const curve='cubic-bezier(.32,.32,.18,1)';
 const face=swFace(target);
 fresh.before(face);
 target.icon.style.visibility='hidden';
 face.style.opacity='0';
 const steps=[1,.95,.9,.84,.78,.73,.67,.61,.54,.46,.38,.3,.24,0];
 const pose=h=>({offset:1-h,transform:'translate3d('+(target.x-160)*h+'px,'+(target.y-240)*h+'px,0) scale('+swMix(1,target.scale,h)+')'});
 const fade=anim(face,steps.map(h=>({...pose(h),opacity:swIconOpacity(h)*swMix(1,target.alpha,swEase(.9,1,h))})),SW_HOME_MS,curve);
 if(fade)fade.onfinish=fade.oncancel=()=>face.remove();
 anim(old,[{filter:'blur(0px)',transform:'scale(1)'},{filter:'blur(7px)',transform:'scale(1.085)'}],SW_HOME_MS,curve);
 return anim(fresh,steps.map(h=>({...pose(h),...swWindow(target,h,swUnit(h*3))})),SW_HOME_MS,curve)
}
function swSnapshot(page){
 const copy=page.cloneNode(true);
 copy.removeAttribute('style');copy.classList.remove('under');
 copy.inert=true;
 for(const input of $$('input[type=password]',copy))input.value='';
 for(const n of $$('[id],[data-act],[data-touch],[data-motion],[data-slot]',copy)){
  for(const a of ['id','data-act','data-touch','data-motion','data-slot'])n.removeAttribute(a)
 }
 return copy
}
function swRecord(quick=false){
 const id=swApp(view()),page=pages.lastElementChild;
 if(!id||!page?.classList.contains(view()+'Page'))return;
 saveScroll();
 const at=recents.findIndex(r=>r.id===id);
 const rec={id,shot:swSnapshot(page),stack:state.stack.map(s=>({...s})),
   scroll:Array.from(page.querySelectorAll('.scroll,.snap,.trayList')).map(n=>[n.scrollTop,n.scrollLeft])};
 if(at>=0)recents.splice(at,1);
 // 连续从底边切换时保留时间顺序，反向滑动可以回到刚才的应用。
 recents.splice(quick&&at>=0?at:0,0,rec);
 if(recents.length>SW_MAX)recents.length=SW_MAX
}
on('leave',()=>{
 if(sw?.leaving&&!sw.committing)swDrop(sw);
 if(sw)return;
 swQuick=null;
 if(!state.locked&&!state.off)swRecord()
});

function swMakeCard(rec){
 const card=document.createElement('div'),frame=document.createElement('div');
 const title=launches[rec.id][0];
 card.className='swCard';frame.className='swFrame';
 card.dataset.act='switchPick:'+rec.id;
 card.setAttribute('role','button');card.setAttribute('aria-label','打开'+title);
 card.innerHTML='<div class="swLabel">'+tileGlyph(rec.id)+'<span>'+title+'</span></div>';
 // 横条属于窗口，放在快照外以免再次记录。真正的触摸区始终在屏幕底边。
 const grip=document.createElement('span');
 grip.className='swGrip';grip.setAttribute('aria-hidden','true');
 frame.append(rec.shot,grip);card.append(frame);
 return {rec,card,frame,grip,label:card.firstElementChild,name:card.querySelector('.swLabel span')}
}
function swMount(){
 const fromHome=!swApp(view());
 const quick=swQuick===view();
 if(!fromHome)swRecord(quick);
 if(!recents.length)return null;
 const origin=quick?Math.max(0,recents.findIndex(r=>r.id===swApp(view()))):0;
 const node=document.createElement('div');
 node.id='switcher';node.inert=true;node.setAttribute('role','group');
 node.setAttribute('aria-label','最近使用的应用');
 node.innerHTML='<div class="swBackdrop" data-act="switchHome" aria-label="回到主屏"><div class="page homePage swHomePage" inert>'+pageHome()+'</div><div class="swTint"></div></div><div class="swStrip"></div>';
 const home=node.querySelector('.swHomePage'),strip=node.querySelector('.swStrip');
 positionHome(home);
 const cards=recents.map(swMakeCard);
 // 新卡始终在旧卡前面。用相邻卡片之间的展开距离改变可见面积，避免中途换层闪跳。
 for(const c of [...cards].reverse())strip.append(c.card);
 screen.insertBefore(node,el('layer'));
 for(const c of cards)c.frame.querySelectorAll('.scroll,.snap,.trayList').forEach((n,i)=>{
  const pos=c.rec.scroll[i];
  if(pos){n.scrollTop=pos[0];n.scrollLeft=pos[1]}
 });
 const initial={index:origin,pan:fromHome?origin-1:origin,shrink:0,lift:0,home:0,enter:0,pull:0,dy:0};
 sw={node,home,tint:node.querySelector('.swTint'),desktopGrip:el('grip'),cards,initial,pos:{...initial},origin,fromHome,scene:scene(),
     open:false,leaving:false,frame:0,raised:null};
 screen.classList.add('switching');
 swShield();
 return sw
}
function swShield(){
 pages.inert=true;statusBar.inert=true;
}
function swStop(s){
 cancelAnimationFrame(s.frame);s.frame=0;
}
function swDrop(s){
 if(s!==sw)return;
 swStop(s);sw=null;s.node.remove();screen.classList.remove('switching');
 s.desktopGrip.style.removeProperty('--desktop-grip');
 if(!s.leaving)syncView()
}
function swLimit(s,x){
 const bound=constrain(x,0,s.cards.length-1);
 return bound+damp(x-bound,.22,.6)
}
function swDraw(s){
 const {index,pan,shrink,lift,home,enter,pull,dy}=s.pos;
 const p=swUnit(lift),h=swUnit(home);
 const focus=Math.round(index);
 const width=320*(1-shrink),stride=width+SW_SEAM;
 const dragRound=swMix(swUnit(shrink*6+Math.abs(pan-Math.round(pan))*4),1,p);
 const rounding=swMix(dragRound,swUnit(h*3),enter);
 const neighbors=swUnit((.68-shrink)/.14);
 // 只有有效页内的位移改变层间距。越界时整叠平移，避免相邻图标交叠。
 const page=constrain(index,0,s.cards.length-1),over=index-page;
 const solo=s.cards.length===1;
 // 缩放原点在左上角，左拖时补回缩窄的宽度，让两端的卡片中心位移互为镜像。
 const shift=solo?over*SW_TRAVEL:over*(SW_GAP+SW_SPREAD)-320*SW_SHRINK*Math.min(0,over);
 const blur=swMix(s.fromHome?swMix(swUnit(pan-s.initial.pan),1,p):dragRound,1,enter)*(1-h);
 // 按住时保持横条跟手。按堆叠进度交接，不能在松手事件里直接切换。
 const cardGrip=(1-swEase(.02,.65,p))*(1-swEase(.1,.32,h)*(1-enter));
 // 贴底快切时左右窗口各带一条。向上缩小时只保留手中窗口的横条。
 const sideGrip=cardGrip*(1-swEase(.1,.3,shrink));
 const desktopGrip=s.fromHome?1-swEase(0,.4,blur):s.returning?swEase(.55,.93,h):0;
 s.desktopGrip.style.setProperty('--desktop-grip',String(desktopGrip));
 const target=s.anchor||{x:160,y:144,scale:.12};
 if(s.face){
  s.face.style.opacity=String(swIconOpacity(h));
  s.anchor.icon.style.opacity=String((1-enter)*(1-swEase(.06,.54,h)))
 }
 // 滤镜只影响桌面，不在包含长列表的根节点上级联逐帧变量。
 s.home.style.filter='blur('+(7*blur)+'px) saturate('+(1+.15*blur)+')';
 s.home.style.transform='scale('+(1+.085*blur)+')';
 s.tint.style.opacity=String(blur*(1-enter));
 // 落定前让真实桌面接替缩放副本，消除最后一帧图标栅格化的差异。
 if(s.returning)s.node.style.opacity=String(1-swEase(.965,1,h));
 s.cards.forEach((c,i)=>{
  const d=i-index,depth=Math.abs(d);
  const offset=i-page,level=solo?0:Math.min(3,depth);
  const slotX=SW_CENTER-SW_GAP*offset+SW_SPREAD*swUnit(-offset)+shift;
  const raised=c===s.raised;
  const close=i===focus?h:0;
  // 预览底边随手指移动。换到堆叠时从最后一帧的大小和位置直接插值。
  const scale=swMix(swMix(1-shrink,SW_SCALE-level*SW_SHRINK,p),target.scale,close);
  const x=swMix(160*shrink+(pan-i)*stride,slotX,p);
  const y=swMix(160*shrink,87+level*4,p)+pull;
  const tx=swMix(x,target.x-160*target.scale,close),ty=swMix(y,target.y-240*target.scale,close)+(raised?dy:0);
  const visible=i===s.origin?1:swMix(neighbors,1,p)*(1-enter);
  const fade=i!==focus?swUnit(1-h*3):s.anchor?1:swUnit((1-h)/.64);
  const alpha=visible*fade*(raised?swUnit(1+Math.min(0,dy+120)/260):1);
  c.card.style.transform='translate3d('+tx+'px,'+ty+'px,0) scale('+scale+')';
  c.card.style.opacity=String(alpha);
  c.grip.style.setProperty('--grip-alpha',String(i===s.origin?cardGrip:sideGrip));
  c.frame.style.borderRadius=(34*rounding)+'px';
  // 先淡掉投影再开启裁切，避免抬手第一帧突然切掉整圈阴影。
  if(close||c.frame.style.getPropertyValue('--shadow')){
   if(close)c.frame.style.setProperty('--shadow',String(1-swEase(0,.24,close)));
   else c.frame.style.removeProperty('--shadow')
  }
  if(close>.24&&s.anchor)Object.assign(c.frame.style,swWindow(target,close,rounding));
  else if(c.frame.style.clipPath)Object.assign(c.frame.style,{clipPath:'',opacity:'',filter:''});
  c.frame.style.setProperty('--shade',String(Math.min(.5,depth*.16)*p));
  c.label.style.opacity=String(swUnit((p-.38)/.62)*(1-h)*swUnit((tx+22)/22));
  c.name.style.opacity=String(swUnit(1-depth*3));
  c.card.classList.toggle('on',i===focus);
  c.card.tabIndex=i===focus?0:-1
 })
}

// 临界阻尼解析解，速度以逻辑像素/ms 或卡片/ms 计。重抓时直接从最后显示帧继续。
function swSettle(s,to,velocity={},finish=null,ms=340){
 swStop(s);
 const start={...s.pos},t0=performance.now(),keys=Object.keys(to);
 const w=(to.home===1?6:8)/ms;
 function frame(now){
  if(s!==sw)return;
  const t=Math.max(0,now-t0),done=motion.matches||t>=ms;
  // 最后一段平滑消除弹簧余量，换回真实桌面时图标位置和大小完全一致。
  const decay=Math.exp(-w*t)*swUnit((ms-t)/(ms*.25));
  for(const k of keys){
   const delta=start[k]-to[k];
   const speed=constrain(velocity[k]||0,-Math.abs(delta)*w,Math.abs(delta)*w);
   s.pos[k]=done?to[k]:to[k]+(delta+(speed+w*delta)*t)*decay
  }
  swDraw(s);
  if(done){s.frame=0;finish?.()}else s.frame=requestAnimationFrame(frame)
 }
 frame(t0)
}
function swDeck(s,index,velocity=0){
 s.open=true;s.node.inert=false;
 s.node.classList.add('shown');
 const selected=constrain(Math.round(index),0,s.cards.length-1);
 if(!s.pos.lift)s.pos.index=selected;
 swSettle(s,{index:selected,lift:1,home:0,enter:0,pull:0,dy:0},{index:velocity/SW_TRAVEL},()=>{s.raised=null})
}
// 只在确认展开时让左邻卡居中。原应用仍是取消手势时的返回目标。
function swOpeningIndex(s){
 return !s.fromHome&&s.cards[s.origin+1]?s.origin+1:s.origin
}
export function openSwitcher(){
 if(sw||state.locked||state.off||state.shutdown||state.overlay||state['desk'])return false;
 const s=swMount();if(!s)return false;
 swDeck(s,swOpeningIndex(s));
 return true
}

function swAnchor(s,i){
 const c=s.cards[i],root=c?.rec.stack[0];
 if(s.anchor)s.anchor.icon.style.opacity='';
 s.face?.remove();
 s.anchor=c?swHomeTarget(s.home,root.homeApp===c.rec.id?root.homeSource:c.rec.id):null;
 s.face=s.anchor?swFace(s.anchor):null;
 if(s.face)c.card.append(s.face)
}
function swRestore(rec,quick=false,fromIcon=false){
 remember();
 if(!quick){
  recents.splice(recents.indexOf(rec),1);recents.unshift(rec)
 }
 state.stack=rec.stack.map(entry=>({...entry}));
 swQuick=quick?view():null;
 paint(fromIcon?'forward':'',true)
}
function swExit(s,kind,i=s.origin,vx=0,vy=0){
 if(s!==sw||s.leaving)return;
 const rec=s.cards[i]?.rec;
 const cancel=kind==='cancel',home=kind==='home';
 if(home&&!s.pos.home)swAnchor(s,i);
 s.open=false;s.leaving=true;s.returning=home;s.node.inert=true;
 s.node.classList.add('leaving');
 // 先接好真正的目标页面。退场动画不挡下一次操作，也不会用过期回调改写新页面。
 s.committing=true;
 if(cancel)syncView();
 else if(home){
  // 结束连续快切，主屏下次上拉时应当看到刚刚使用的应用。
  const active=swQuick===view()?recents.findIndex(r=>r.id===swApp(view())):-1;
  if(active>0)recents.unshift(...recents.splice(active,1));
  remember();swQuick=null;state.stack=[{id:'home'}];paint('',true)
 }else swRestore(rec,kind==='quick');
 s.committing=false;
 // 点击侧卡从它自己的位置展开。深拉松手只收向图标，避免先放大再缩小。
 if(s.pos.lift===1){s.pos.pan=i;s.pos.shrink=0}
 const to=home?{home:1,enter:0,dy:0}:cancel?s.initial:{...s.initial,index:s.pos.index,pan:i,lift:0,home:0};
 swSettle(s,to,{pan:vx/(320+SW_SEAM),home:-vy/320,lift:-vy/SW_LIFT},()=>swDrop(s),home?SW_HOME_MS:300)
}

function swDismiss(s,card,vy){
 const i=s.cards.indexOf(card);
 if(i<0)return;
 swStop(s);
 // 松手即提交。离场的只是一张不可点的预览，下一次拖动无需等动画结束。
 const dy=s.pos.dy;
 const before=s.cards.map(c=>c.card.style.transform);
 card.card.inert=true;card.card.classList.remove('on');card.card.classList.add('gone');
 const duration=constrain(252+vy*50,130,250);
 if(motion.matches)card.card.remove();
 else{
  const fly=card.card.animate([{translate:'0 0',opacity:card.card.style.opacity},
    {translate:'0 '+Math.min(-30,-450-dy)+'px',opacity:0}],
    {duration,easing:'cubic-bezier(.18,.66,.36,1)',fill:'forwards'});
  fly.onfinish=fly.oncancel=()=>card.card.remove()
 }
 recents.splice(recents.indexOf(card.rec),1);
 s.cards.splice(i,1);before.splice(i,1);
 s.raised=null;s.pos.dy=0;
 if(!s.cards.length){swExit(s,'home',0);return}
 // 熄屏再点亮也不能重新露出刚刚关闭的那个应用。
 if(card.rec.id===swApp(view())){
  remember();state.stack=[{id:'home'}];s.scene=scene();swQuick=null;
  paint('',true)
 }
 const old=Math.round(s.pos.index);
 s.pos.index=constrain(old-(i<old?1:0),0,s.cards.length-1);
 // 可能在展开动画结束前就抓起卡片。补位终点必须是完全展开的布局。
 s.pos.lift=1;s.pos.home=0;s.pos.pull=0;
 swDraw(s);
 if(!motion.matches)s.cards.forEach((c,j)=>{
  const to=c.card.style.transform;
  if(before[j]!==to)c.card.animate([{transform:before[j]},{transform:to}],
   {duration:260,easing:'cubic-bezier(.2,.8,.25,1)'})
 })
}

// 起手只占底边。底角控制中心、锁屏、弹层、桌面编辑已由 gestures.ts 优先处理。
export function swEdge(g){
 return g.y>=462||(!g.zone&&g.y>=448)
}
export function swBegin(g,dx,dy){
 if(!swEdge(g)||state.off||state.locked||state.shutdown||state.overlay||state['desk'])return;
 if(dy>0&&dy>Math.abs(dx))return;
 if(sw?.leaving)swDrop(sw);
 if(sw)return;
 const s=swMount();
 if(!s){
  // 没有最近应用时只缩放当前桌面。再次上拉从回弹的可见比例接手。
  if(view()==='home'&&-dy>Math.abs(dx)){
   const node=g.front.querySelector('.homeContent');
   if(node){
    const scale=parseFloat(getComputedStyle(node).scale)||1;
    node.getAnimations().forEach(a=>a.cancel());
    const amount=constrain((1-scale)/SW_HOME_COMPRESS,0,.99);
    g.node=node;
    g.sw={kind:'emptyHome',start:SW_HOME_HALF*amount/(1-amount)}
   }
  }
  return view()!=='apps'
 }
 // 点图标后立即上滑，用开启动画已呈现的进度接管窗口和背景。
 // 接下来手指直接控制 pan 和 shrink，剩余的开启动画可被松手打断。
 if(!s.fromHome&&pageTween&&pages.querySelector(':scope > .swFace')){
  const progress=pageTween.effect.getComputedTiming().progress;
  if(progress!=null&&progress<1){
   swAnchor(s,s.origin);
   if(s.anchor){
    s.pos.home=1-progress;s.pos.enter=1;
    swSettle(s,{home:0,enter:0},{},null,Math.max(100,SW_HOME_MS*(1-progress)))
   }
  }
 }
 g.sw={s,kind:'edge',x:0,y:0,time:g.start,pause:null,deep:false};
 return true
}

function swTrack(d,dx,reach){
 const s=d.s;
 // 短程底边横移保持近全屏。拉到屏幕中部后逐渐减小缩放速度，允许来回拖动。
 const linear=Math.min(reach,SW_DEEP)/320;
 const tail=1-SW_MIN_SCALE-SW_DEEP/320;
 const shrink=linear+tail*(1-Math.exp(-Math.max(0,reach-SW_DEEP)/(320*tail)));
 const stride=320*(1-shrink)+SW_SEAM;
 const free=swUnit((shrink-.24)/.36);
 // 靠底边时有邻卡的一侧可直接快切，无邻卡的一侧有阻力。
 // 深拉后横移只移动手里这张卡，不把横向位移解释成切换应用。
 const adjacent=s.cards[s.origin+Math.sign(dx)];
 const edge=adjacent?dx:damp(dx,86,.65);
 const limit=160*shrink;
 const within=constrain(dx,-limit,limit);
 const floating=within+damp(dx-within,26,.5);
 s.pos.pan=s.origin+swMix(edge,floating,free)/stride;
 s.pos.shrink=shrink;
 s.pos.pull=-damp(Math.max(0,reach-236),82,.52);
 d.deep=reach>=(d.deep?SW_LIFT:SW_DEEP)
}
function swEdgeMove(d,dx,dy){
 const s=d.s,reach=Math.max(0,-dy);
 if(dx===d.x&&dy===d.y)return;
 const now=performance.now(),dt=Math.max(2,now-d.time);
 const speed=Math.hypot(dx-d.x,dy-d.y)/dt;
 d.time=now;d.x=dx;d.y=dy;
 if(s.fromHome){
  // 主屏底边唤回最近应用时从左侧拉入。短拉只露一角，撤回时沿原路退出。
  const up=swUnit(reach/SW_LIFT);
  s.pos.shrink=(1-SW_SCALE)*up;
  const side=swLimit(s,s.origin+dx/(320*(1-s.pos.shrink)+SW_SEAM));
  s.pos.pan=swMix(s.initial.pan+swUnit(dx/180),side,up)
 }else swTrack(d,dx,reach);
 swDraw(s);
 // 不在计时器里触发展开。记录最早可提交的时间，允许停稳后继续横移或反悔。
 const pause=d.pause;
 if(d.deep||reach<48){d.pause=null;return}
 if(pause&&(now>=pause.at||Math.hypot(dx-pause.x,dy-pause.y)<=2))return;
 d.pause=Math.abs(dx)<=reach*1.15?{x:dx,y:dy,at:now+(speed>.8?110:145)}:null
}
function swEndEdge(d,valid,vx,vy){
 const s=d.s,reach=-d.y;
 if(!valid){swExit(s,'cancel');return}
 const pause=d.pause;
 if(pause&&performance.now()>=pause.at){
  const distance=d.x-pause.x,vertical=d.y-pause.y;
  if(vertical>22&&(reach<54||vy>.32||vertical>60)){
   swExit(s,'cancel',s.origin,vx,vy);return
  }
  if(vertical<-22&&(vy<-.35||vertical<-68)){
   swExit(s,s.fromHome?'cancel':'home',s.origin,vx,vy);return
  }
  const base=swOpeningIndex(s);
  const dest=Math.abs(distance)>6&&Math.abs(distance)>Math.abs(vertical)
   ?swProjected(base,swLimit(s,base+distance/SW_TRAVEL),distance,vx):base;
  swDeck(s,dest,vx);return
 }
 if(d.deep){
  swExit(s,vy>.34?'cancel':'home',s.origin,vx,vy);return
 }
 const horizontal=Math.abs(d.x)>Math.max(20,reach*.86);
 if(horizontal){
  const delta=d.x+constrain(vx,-1.8,1.8)*100;
  const step=Math.sign(delta);
  const i=s.fromHome?0:s.origin+step;
  if(Math.abs(delta)>76&&d.x*delta>0&&(!s.fromHome||step>0)&&s.cards[i]){
   swExit(s,'quick',i,vx,vy);return
  }
  if(reach<68){swExit(s,'cancel');return}
 }
 if(vy>.34||reach<18){swExit(s,'cancel',s.origin,vx,vy);return}
 if(reach>=64&&vy>-.34){swDeck(s,swOpeningIndex(s),vx);return}
 if((!s.fromHome||view()==='apps')&&(reach>=68||reach+Math.max(0,-vy)*96>80)){
  swExit(s,'home',s.origin,vx,vy);return
 }
 swExit(s,'cancel',s.origin,vx,vy)
}

function swProjected(base,index,dx,vx){
 const projected=index+constrain(vx,-2,2)*100/SW_TRAVEL;
 if(Math.abs(dx)>18&&Math.abs(vx)>.42&&dx*vx>0&&Math.round(projected)===Math.round(base))
  return Math.round(base)+Math.sign(vx);
 return projected
}

export function switcherGesture(g,dx,dy,horizontal){
 const s=sw;if(!s?.open)return false;
 const card=s.cards.find(c=>c.card===g.button);
 const kind=horizontal?'browse':g.y>=436?'home':card?'card':'browse';
 swStop(s);
 for(const c of s.cards)c.card.getAnimations().forEach(a=>a.cancel());
 if(kind==='home')swAnchor(s,Math.round(s.pos.index));
 s.pos.dy=0;
 s.raised=kind==='card'?card:null;
 g.sw={s,kind,card,base:s.pos.index};
 return true
}
on('gestureMove',(g,dx,dy)=>{
 const d=g.sw,s=d?.s;
 if(d?.kind==='emptyHome'){
  const pull=Math.max(0,d.start-dy);
  g.node.style.scale=String(1-SW_HOME_COMPRESS*pull/(pull+SW_HOME_HALF));
  return true
 }
 if(!s||s!==sw||s.leaving)return;
 if(d.kind==='edge')swEdgeMove(d,dx,dy);
 else{
  if(d.kind==='browse')s.pos.index=swLimit(s,d.base+dx/SW_TRAVEL);
  if(d.kind==='card')s.pos.dy=dy>0?damp(dy,35):dy;
  if(d.kind==='home')s.pos.home=swUnit(-dy/180);
  swDraw(s)
 }
 return true
});
on('gestureEnd',(g,valid,dx,dy)=>{
 const d=g.sw,s=d?.s;
 if(d?.kind==='emptyHome'){
  const scale=Number(g.node.style.scale)||1;
  g.node.style.scale='';
  if(scale<1&&g.node.isConnected)rebound(g.node,t=>({scale:swMix(scale,1,t)}),300,0,.35);
  return true
 }
 if(!s||s!==sw||s.leaving)return;
 const {x:vx,y:vy}=lastVelocity(g);
 if(d.kind==='edge')swEndEdge(d,valid,vx,vy);
 else if(d.kind==='home'&&valid&&vy<.32&&dy<-16&&(-dy-vy*95>55))swExit(s,'home',Math.round(s.pos.index),0,vy);
 else if(d.kind==='card'&&valid&&dy<-24&&vy<.26&&(-dy-vy*110>90))swDismiss(s,d.card,vy);
 else if(valid&&d.kind==='browse')swDeck(s,swProjected(d.base,s.pos.index,dx,vx),vx);
 else swDeck(s,d.base);
 return true
});

// 用与触摸相同的提交路径，避免键盘换卡触发播放器的上一首/下一首。
export function swKey(key){
 if(!sw?.open)return false;
 const i=Math.round(sw.pos.index);
 if(key==='Escape'||key==='h')swExit(sw,'home',i);
 else if(!['ArrowLeft','ArrowRight','Delete','Backspace','Enter',' '].includes(key))return false;
 else{
  if(key==='ArrowLeft'||key==='ArrowRight')swDeck(sw,i+(key==='ArrowLeft'?1:-1));
  else if(key==='Delete'||key==='Backspace')swDismiss(sw,sw.cards[i],-1);
  else swExit(sw,'pick',i)
 }
 return true
}
on('action',(k,arg)=>{
 if((k==='launch'||k==='now')&&view()==='home'&&!state['desk']&&!sw?.open){
  const key=k==='now'?'glCover':arg;
  swPendingLaunch=key;
  queueMicrotask(()=>{if(swPendingLaunch===key)swPendingLaunch=null});
  const recent=Object.hasOwn(homeApps,key)&&recents.find(r=>r.id===key);
  if(recent){swRestore(recent,false,true);return true}
 }
 if(!sw?.open)return;
 if(k==='switchPick'){
  const i=sw.cards.findIndex(c=>c.rec.id===arg);
  if(i>=0)swExit(sw,'pick',i);
  return true
 }
 if(['switchHome','home','apps'].includes(k)){swExit(sw,'home',Math.round(sw.pos.index));return true}
});
on('back',()=>{if(sw?.open){swExit(sw,'home',Math.round(sw.pos.index));return true}});
on('hold',()=>!!sw?.open);
on('sync',()=>{
 if(state.shutdown){recents.length=0;swQuick=null}
 if(!sw||sw.committing)return;
 if(sw.leaving){
  if(state.locked||state.off||state.overlay)swDrop(sw);
  return
 }
 if(state.locked||state.off||state.overlay||scene()!==sw.scene)swDrop(sw);
 else swShield()
});
on('reset4',()=>{recents.length=0;swQuick=null;if(sw)swDrop(sw)});
