/**
 * device/pod.ts
 * 由 legacy/index.html 拆分：原行 8833-9008
 */
import { tap } from '@/engine/core/actions';
import { deck4, deckStep4, groupCover4, openFlowItem4 } from '@/engine/core/album-deck';
import { signalUse } from '@/engine/core/device-tick';
import { $, $$, constrain, el, esc, fmtHz, layer, motion, on, pages, screen, shortTime, statusBar } from '@/engine/core/dom';
import { down } from '@/engine/core/gestures';
import { tabs } from '@/engine/core/library';
import { isSpoken } from '@/engine/core/music-model';
import { speedRate, toggle } from '@/engine/core/playback';
import { byId, library } from '@/engine/data/demo-library';
import { homeSlots } from '@/engine/data/home-widgets';
import { itemLabel, slotCount } from '@/engine/data/home';
import { icon } from '@/engine/data/icons';
import { panelContext4, panelStep4, podIndex4, podPager4, podPanels4, wheelHomePreview4, wheelSlot4 } from '@/engine/device/launcher';
import { dialSeek4, endDialSeek4, focusKey4, focusWheel4, focusables4, holdPlay4, markFocus4, remote4, rimTurn4, showDial4, wheel4 } from '@/engine/device/remote';
import { tray } from '@/engine/overlays/quick';
import { chapterRows4 } from '@/engine/screens/chapters';
import { flowIndex } from '@/engine/screens/flow';
import { screenScale } from '@/engine/stage/index';
import { cfg, current, scene, state, view } from '@/engine/state/store';
import { declare, register } from '@/engine/ui/extensions';
import { entries } from '@/engine/ui/guide';
import { cover, toast } from '@/engine/ui/kit';
import { back, closeOverlay, openDirect } from '@/engine/ui/nav';
import { progress } from '@/engine/ui/render';

// Compact display for the same active stack, queue, playback clock and selection.
// A short tap on any projected row dispatches the original action. No mirrored library.
export const podDisplay4=el('podDisplay4');
export let podBuilding4=false,podCache4=null;
export function setPodVisible4(active){
 screen.classList.toggle('podFront4',active);
 for(const el4 of [pages,layer,statusBar,el('grip')]){
  if(active)el4.setAttribute('aria-hidden','true');else el4.removeAttribute('aria-hidden')
 }
}
export function podLabel4(node){
 const track=node.closest('.track')?.dataset.song,slot=node.closest('.slot');
 const key=slot&&homeSlots()[+slot.dataset.slot];
 if(track&&byId.has(track))return byId.get(track).title;
 if(key)return key==='panel'?'正在播放':itemLabel(key);
 const main=$('.rowtext strong,.oneLine,b,strong,.prefRow>span',node);
 return (main?.textContent||node.getAttribute('aria-label')||node.innerText||node.textContent||'打开').trim().split('\n')[0]
}
export function podTitle4(){
 if(state.overlay)return $('.trayH strong,.tray h3,.tray h2,.tray h4',layer)?.textContent||'选项';
 if(state.locked)return '已锁定';
 const title=({home:'R3 Pro II',now:isSpoken(current())?'正在听书':'正在播放',lyrics:'歌词',library:scene().wheelTab5?(tabs[scene().tab]||'歌曲'):'音乐',flow:'唱片架'})[view()];
 return title||$('.bar h2',pages.lastElementChild)?.textContent||entries.flatMap(v=>v[1]).find(v=>v[0]===view())?.[1]||'R3 Pro II'
}
export function podOmit4(){
 if(state.off||state.desk||['eq','studio','graphic','voicing','style','searchPrefs'].includes(view()))return true;
 if(state.locked)return true;
 if(!state.overlay&&view()==='info'&&scene().podDetail5)return false;
 if(state.overlay)return !!$('input:not([type=range]),textarea,video',layer);
 return !state.locked&&(['artView','search','homeCatalog','previewWords4','info','about'].includes(view())||!!$('input:not([type=range]),video,textarea,.board4,.clockFace',pages.lastElementChild)&&view()!=='settings')
}
export function podHeader4(title){
 return `<div class="podHead4"><button data-pod="quick" aria-label="快捷控制">${icon(state.locked?'lock':state.playing?'play':'pause',13)} ${icon('down',13)}</button>${podPager4(title)}<button data-pod="fold" aria-label="收起转轮" title="收起转轮，恢复全屏触控">${icon('expand',15)}</button></div>`
}
export function podPlay4(t){
 const pos=state.list.indexOf(t.id),talk=isSpoken(t);
 return `<div class="podHero4">
 <button data-pod="${talk?'chapters4':'art'}" aria-label="${talk?'章节列表':'全屏封面'}" class="podArt4">${cover(t)}</button>
 <div class="podSong4"><small>${Math.max(1,pos+1)} / ${Math.max(1,state.list.length)}　${talk?speedRate()+'×':esc(t.fmt||t.format||'')}</small>
 <button data-pod="menu"><b dir="auto">${esc(t.title)}</b></button>
 ${talk?`<button data-pod="chapters4">章节 · ${chapterRows4(t).length}</button><button data-pod="marks">书签 · ${cfg.marks[t.id]?.length||0}</button>`:`<button data-pod="artist">${esc(t.artist)}</button><button data-pod="album" aria-label="打开专辑 ${esc(t.album)}">${esc(t.title===t.album?([t.bits?t.bits+' bit':'',fmtHz(t.rate)].filter(Boolean).join(' · ')||t.album):t.album)}</button>`}</div></div>
 <button class="podProgress4 ${wheel4.seeking?'tuning4':''}" data-pod="seek" aria-label="调整进度"><i><b data-fill></b></i>
 <div><small data-time></small><span>${wheel4.seeking?'中键确认 · MENU 取消':shortTime()}</span><small data-time="left"></small></div></button>`
}
export function podRecord4(){
 const s=scene(),items=state.groupItems,i=flowIndex(s.idx||0),g=items[i];
 if(!g)return `<button class="podEmpty4" data-pod="back">暂无唱片　返回</button>`;
 return `<div class="podRecords4">${[-1,0,1].map(n=>{
  const v=items[flowIndex(i+n)];
  return `<button class="pr${n+1}" data-pod="deck${n+1}" aria-label="${esc(v.name)}">${groupCover4(v)}</button>`
 }).join('')}</div><button data-pod="deck1" class="podRecName4"><b class="oneLine">${esc(g.name)}</b></button>`
}
export function podOptions4(){
 return `<div class="podQuick4">${[['fold','expand','收起转轮'],['settings','settings','设置'],['eqOpen4','sliders','均衡器'],['sleep','moon','睡眠定时']].map(([id,ic,label])=>`<button data-pod="${id}">${icon(ic,20)}${label}</button>`).join('')}</div><button class="podSlider4" data-pod="qsSwap">${icon(cfg.wheelBright4?'sun':'speaker',18)} <i><b style="width:${cfg.wheelBright4?cfg.bright:cfg.vol}%"></b></i> ${cfg.wheelBright4?cfg.bright:cfg.vol}</button>`
}
export function podLines4(rows,index){
 const home=view()==='home'&&!state.overlay;
 const t=current(),removing=state.overlay==='removeTrack4',q=state.overlay==='question4'||state.overlay==='shutting4'||removing,max=removing?3:q?2:5;
 const from=constrain(index-2,0,Math.max(0,rows.length-max));
 const cards=rows.slice(from,from+max).map((n,i)=>{
  const label=podLabel4(n),selected=from+i===index,flag=n.getAttribute('aria-checked');
  const v=flag!==null?(flag==='true'?'开':'关'):n.matches('input')?n.value:$('small',n)?.textContent;
  const extra=n.dataset.tuning4?'−  '+v+'  +':n.classList.contains('hot')?icon('tick',16):v&&!n.closest('.slot')?esc(v):icon('right',13,2.4);
  return `<button data-pod="row" data-id="${from+i}" aria-pressed="${selected}"><span><b dir="auto">${esc(label)}</b></span><small>${extra}</small></button>`
 }).join('');
 const count=slotCount(homeSlots());
 return `${q?`<p class="podPrompt4" style="height:${removing?70:108}px">${esc($('.tray p',layer)?.textContent||'')}</p>`:''}<div class="podColumns4 ${home?'front4':''}">
 <div class="podRows4">${cards||'<button data-pod="fold">展开查看此页</button>'}</div>${home?wheelHomePreview4(rows[index],count):rows.length>max?`<i class="podThumb4" style="top:${(from/rows.length*100).toFixed(2)}%;height:${(max/rows.length*100).toFixed(2)}%"></i>`:''}</div>`
}
export function renderPod4(force=false){
 if(!wheel4.embedded||remote4.hidden||podBuilding4)return;
 podBuilding4=true;
 try{
  const omit=podOmit4();
  remote4.classList.toggle('away4',omit);setPodVisible4(!omit);
  if(omit)return;
  const dark=cfg.dialStyle4===2||!cfg.dialStyle4&&[1,2].includes(cfg.metal);
  remote4.classList.toggle('graphite4',dark);
  const overlay=state.overlay,t=current(),locked=state.locked&&!overlay;
  const now=!overlay&&(locked||view()==='now'&&!state.tools),flow=!overlay&&!locked&&deck4(scene()),qs=overlay==='quick';
  const ext=panelContext4()&&view()!=='now';
  const rows=now||flow||qs||ext?[]:focusables4();
  let active=rows.findIndex(n=>n.classList.contains('dialFocus4'));
  if(active<0)active=constrain(wheel4.focus.get(focusKey4())?.i||0,0,Math.max(rows.length-1,0));
  const title=podTitle4(),sig=[focusKey4(),title,t.id,ext?podIndex4():'',cfg.visual4,state.playing,state.locked,scene().idx,active,rows.length,rows[active]?.value,rows[active]?.dataset.tuning4,!!wheel4.seeking,qs?cfg.vol+'~'+cfg.bright+cfg.wheelBright4:'',shortTime()].join('/');
  const old=podCache4;
  if(!force&&old&&sig===old.sig&&old.scope===(overlay?layer.firstElementChild:pages.lastElementChild)&&old.active===rows[active])return;
  podCache4={sig,rows,scope:overlay?layer.firstElementChild:pages.lastElementChild,active:rows[active],key:focusKey4()};
  let body='';
  if(ext)body=podPanels4();
  else if(now)body=podPlay4(t);
  else if(flow)body=podRecord4();
  else if(qs)body=podOptions4();
  else body=podLines4(rows,active);
  podDisplay4.innerHTML=podHeader4(qs?'快捷控制':title)+body;
  $$('.podRows4 [aria-pressed=true] b,.podSong4 b',remote4).forEach(n=>{
   const shift=n.scrollWidth-n.parentElement.clientWidth;
   if(shift>2){n.style.setProperty('--shift4',-shift+'px');if(!motion.matches){n.classList.add('podTicker4');n.style.animationDuration=Math.max(4800,shift*52)+'ms'}}
  });
  if(now||ext)progress(true)
 }finally{podBuilding4=false}
}
export function podTap4(button){
 signalUse();const target=button.dataset.pod;
 if(target==='fold')return showDial4(false);
 if(state.locked)return;
 if(target==='row'){
  const n=podCache4.rows[Number(button.dataset.id)];if(!n?.isConnected||podCache4.key!==focusKey4())return;
  wheel4.focus.set(focusKey4(),{i:+button.dataset.id,act:n.dataset.act,slot:wheelSlot4(n)?.key});
  if(n.matches('input')){markFocus4(n);if(n.dataset.tuning4)delete n.dataset.tuning4;else n.dataset.tuning4='1';renderPod4(true)}
  else tap(n.dataset.act);
  return
 }
 if(target==='select')return podCache4.active&&tap(podCache4.active.dataset.act);
 if(target==='quick')return state.overlay?back():tap('quick');
 if(target==='deck1')return openFlowItem4();
 if(target==='deck2'||target==='deck0'){deckStep4(target==='deck2'?1:-1);renderPod4();return}
 if(target==='qsSwap')return holdPlay4();
 if(target==='seek')return wheel4.seeking?endDialSeek4(true):dialSeek4(0);
 if(['eqOpen4','sleep','chapters4','marks'].includes(target))return tap(target);
 if(target==='art')return tap('artView');
 if(target==='nextpanel')return panelStep4(1);
 if(target==='v')return tap('cycleV4');
 if(target==='resumeLyric')return tap('resync'),renderPod4(true);
 if(target==='line')return tap('line:'+button.dataset.id),renderPod4(true);
 if(target==='menu')return tap(isSpoken(current())?'chapterMenu':'trackmenu');
 if(['artist','album','back','settings','home'].includes(target))tap(target)
}
export let podTouch4=null;

export function ipodMode4(){
 if(!remote4.hidden){showDial4(false);if(state.overlay==='quick')closeOverlay();return}
 cfg.dialPlace4=0;showDial4(true);if(remote4.classList.contains('away4'))toast('返回列表后显示转轮')
}

podDisplay4.addEventListener('pointerdown',e=>{
 const btn=e.target.closest('[data-pod]');podTouch4={id:e.pointerId,x:e.clientX,y:e.clientY,btn,when:performance.now()};
 podDisplay4.setPointerCapture(e.pointerId);e.preventDefault();signalUse()
});
podDisplay4.addEventListener('pointerup',e=>{
 const g=podTouch4;podTouch4=null;if(!g||g.id!==e.pointerId)return;
 const x=(e.clientX-g.x)/screenScale,y=(e.clientY-g.y)/screenScale;
 if(Math.abs(x)>36&&Math.abs(x)>Math.abs(y)){
  if(view()==='home'&&!state.overlay&&!state.locked&&slotCount(homeSlots())>1){
   const next=constrain(state.flip+(x>0?-1:1),0,slotCount(homeSlots())-1);
   tap('homePage:'+next);focusWheel4();renderPod4(true);return
  }
  if(panelContext4())panelStep4(x<0?1:-1);else if(x>0)back();return
 }
 if(Math.abs(y)>30){
  if(y>0&&(g.y-screen.getBoundingClientRect().top)/screenScale<52&&!state.locked&&!state.overlay){tap('quick');return}
  if(y<0&&view()==='home'&&!state.locked&&!state.overlay){tap('apps');return}
  if(y<0&&state.overlay==='quick'){closeOverlay();return}
  for(let j=0;j<Math.min(5,Math.round(Math.abs(y)/32));j++)rimTurn4(-Math.sign(y));
  return
 }
 if(g.btn?.isConnected)podTap4(g.btn)
});
podDisplay4.addEventListener('click',e=>{const b=e.target.closest('[data-pod]');if(!e.detail&&b)podTap4(b)});
on('focus4',()=>renderPod4());
on('render',()=>renderPod4());
on('tick',()=>{
 if(wheel4.embedded&&!state.off&&view()==='lyrics'&&!state.overlay&&wheel4.lyricLine4!==state.lastLyric){wheel4.lyricLine4=state.lastLyric;renderPod4()}
 if(wheel4.embedded&&!state.off&&(wheel4.playing!==state.playing||wheel4.minute!==shortTime())){
  wheel4.playing=state.playing;wheel4.minute=shortTime();renderPod4()
 }
});
screen.addEventListener('input',e=>{if(wheel4.embedded&&e.target.matches('input[type=range]'))renderPod4()});
register('podToggle4',ipodMode4);
declare('ipod4','iPod 模式',['settings','controls'],'主屏与操作','屏内转轮。转动选歌，中键确认，按 MENU 返回。','wheel',null,()=>{
 if(!remote4.hidden)showDial4(false);openDirect('home');cfg.dialPlace4=0;showDial4(true)
});
declare('ipodPlay4','转轮播放',['settings','controls'],'主屏与操作','中键进入定位，转动预览，再按中键跳转，MENU 取消。','player',null,()=>{
 if(!remote4.hidden)showDial4(false);openDirect('now');cfg.dialPlace4=0;showDial4(true)
});

