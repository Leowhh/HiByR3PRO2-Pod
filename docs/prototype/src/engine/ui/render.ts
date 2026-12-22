/**
 * ui/render.ts
 * 由 legacy/index.html 拆分：原行 3993-4110
 */
import { flowMotion4 } from '@/engine/core/album-deck';
import { bindGraphic } from '@/engine/core/audio-mix';
import { updateWarmth } from '@/engine/core/display';
import { $, $$, constrain, curves, durations, el, fire, layer, mmss, motion, pad, pages, screen, shortTime, statusBar } from '@/engine/core/dom';
import { syncLamp } from '@/engine/core/led';
import { isSpoken } from '@/engine/core/music-model';
import { elapsed, toggle } from '@/engine/core/playback';
import { accentColor, pageMyEq } from '@/engine/core/prefs-model';
import { autoLook4, renderStrip4, stripState4, stripTransport } from '@/engine/core/strip';
import { attachKeyboard4 } from '@/engine/core/typing';
import { library } from '@/engine/data/demo-library';
import { pageHome } from '@/engine/data/home-widgets';
import { icon } from '@/engine/data/icons';
import { prefRoutes } from '@/engine/data/options';
import { displayClock4 } from '@/engine/data/timezones';
import { bindFeature } from '@/engine/overlays/feature';
import { paintRange } from '@/engine/overlays/layer';
import { pageShelf } from '@/engine/overlays/queue';
import { lockScreen, overlayContent } from '@/engine/overlays/quick';
import { bindTimer, pageClock, pageSleep, sleepLabel } from '@/engine/screens/clock';
import { homeCatalog } from '@/engine/screens/desktop';
import { pageEQ } from '@/engine/screens/eq';
import { pageFlow, pageFlowSet, positionFlow } from '@/engine/screens/flow';
import { calendarText } from '@/engine/screens/home';
import { pageInfo } from '@/engine/screens/info';
import { pageFavorites, pageGroup, pageLibrary, pageLocal, pageQueue } from '@/engine/screens/library';
import { followLyric, pageLyrics } from '@/engine/screens/lyrics';
import { bindNow, pageImmersive } from '@/engine/screens/now';
import { bindSearch, pageSearch } from '@/engine/screens/search';
import { spokenNow } from '@/engine/screens/spoken';
import { cfg, current, scene, state, view } from '@/engine/state/store';
import { swConsumeLaunch, swAnimateLaunch } from '@/engine/ui/app-switcher';
import { anim } from '@/engine/ui/kit';
import { positionHome } from '@/engine/ui/motion-layout';
import { backStack } from '@/engine/ui/nav';
import { attachPrefs } from '@/engine/ui/prefs';
import { pageNow } from '@/engine/ui/screen-chrome';

export const routes={
 home:pageHome,now:()=>isSpoken(current())?spokenNow():cfg.layout===1?pageImmersive():pageNow(),shelf:pageShelf,flow:()=>pageFlow(scene()),flowSet:()=>pageFlowSet(scene()),myEQ:pageMyEq,library:()=>pageLibrary(),group:()=>pageGroup(),search:()=>pageSearch(),
 favorites:()=>pageFavorites(),queue:()=>pageQueue(),lyrics:()=>pageLyrics(),info:()=>pageInfo(),
 eq:()=>pageEQ(),clock:()=>pageClock(),sleep:()=>pageSleep(),
 local:()=>pageLocal()
};
export let renderMark=0, pageTween=null, lastSecond=-1, lastSaveTick=0;
export function renderStatus(){
  renderStrip4()
}
export function syncPlay(){
  syncLamp();
  if(stripTransport()!==stripState4.transport)renderStatus();
  screen.classList.toggle('playing',state.playing);
  $$('.toggleplay',screen).forEach(n=>{
    n.innerHTML=icon(state.playing?'pause':'play',n.classList.contains('mainplay')?28:21);
    n.setAttribute('aria-label',state.playing?'暂停':'播放');
  });
  $$('[data-ui="key-play"]').forEach(n=>n.setAttribute('aria-label',state.playing?'暂停':'播放'));
}
export function progress(force=false){
  const t=current(),v=state.scrub??elapsed(),sec=Math.floor(v);
  if(!force&&lastSecond===sec&&state.scrub==null)return;
  lastSecond=sec;
  const frac=constrain(v/(t.len||1),0,1),pct=(frac*100).toFixed(3)+'%';
  screen.style.setProperty('--percent',pct);
  $$('[data-time]',screen).forEach(n=>n.textContent=n.dataset.time==='left'?'−'+mmss(Math.ceil(t.len-v)):mmss(v));
  $$('[data-fill]',screen).forEach(n=>n.style.width=pct);
  $$('[data-touch=seek]',screen).forEach(n=>{n.setAttribute('aria-valuenow',sec);n.setAttribute('aria-valuetext',mmss(sec))});
  if(view()==='lyrics'&&!state.locked)followLyric(v,force);
}
export function clockTick(){
  updateWarmth();
  const now=displayClock4();
  screen.style.setProperty('--clockH',(30*now.getHours()+now.getMinutes()/2)+'deg');
  screen.style.setProperty('--clockM',(now.getMinutes()*6+now.getSeconds()/10)+'deg');
  screen.style.setProperty('--clockS',(now.getSeconds()*6)+'deg');
  $$('[data-currentTime],[data-clock]',screen).forEach(n=>n.textContent=cfg.twelve?((now.getHours()+11)%12+1)+':'+pad(now.getMinutes()):shortTime());
  $$('[data-date4]',screen).forEach(n=>{const date=calendarText();if(n.textContent!==date)n.textContent=date});
  $$('[data-sleep]',screen).forEach(n=>n.textContent=sleepLabel());
}
export function saveScroll(){
  const n=$('.page:last-child .scroll',pages);
  if(n)scene().y=n.scrollTop;
}
export function createPage(){
  const node=document.createElement('section');
  node.className='page '+view()+'Page'+(prefRoutes.includes(view())?' prefs':'');
  node.innerHTML=routes[view()]();
  // 普通标题栏、曲库、文件管理和播放页共用返回边界，生成快照前就移除按钮。
  if(!backStack())node.querySelector('button[data-act="back"]')?.remove();
  node.classList.toggle('turned4',!!scene().turned4);node.classList.toggle('noDur4',!!scene().turned4&&!cfg.flowLength);return node;
}
export function syncView(){
  autoLook4();
  const focus=state.locked||state.off?'':({music:'library',apps:'home',homeCatalog:'home',group:'library',favorites:'library',search:'library',local:'library',info:'now',flow:'library',flowSet:'library',shelf:'library',collections:'library',myEQ:'eq',sound:'sound',studio:'sound',voicing:'sound',graphic:'sound',eq:'sound',spatial:'sound',channel4:'sound'})[view()]||view();
  $$('[data-page]').forEach(b=>{if(b.dataset.page===(focus==='sound'?focus:prefRoutes.includes(view())?'settings':focus))b.setAttribute('aria-current','page');else b.removeAttribute('aria-current')});
  $('#side .power').classList.toggle('asleep',state.off);
  screen.classList.toggle('isHome',view()==='home'&&!state.locked&&!state.overlay);
  screen.classList.toggle('light',cfg.light&&!(view()==='now'&&cfg.layout===1&&!state.locked));
  screen.classList.toggle('cinema',view()==='now'&&cfg.layout===1&&!state.locked);
  screen.style.setProperty('--accent',accentColor());
  screen.classList.toggle('off',state.off);screen.classList.toggle('modal',!!state.overlay||state.locked);
  el('dim').style.opacity=(100-cfg.bright)*.005;
  pages.inert=!!state.overlay||state.locked||state.off;
  statusBar.inert=!!state.overlay||state.locked||state.off;el('grip').inert=statusBar.inert;
  renderStatus();syncPlay();progress(true);clockTick();fire('sync');
}
export function bindPage(n){
  attachPrefs(n);if(view()==='graphic')bindGraphic(n);
  const box=$('.scroll',n);
  if(box){
    if(scene().y>0)box.scrollTop=scene().y;
    if(view()==='queue'&&scene().y==null){
      const cur=$('.track.current',box);if(cur)box.scrollTop=Math.max(0,cur.offsetTop-64);
    }
  }
  $$('input[type=range]',n).forEach(paintRange);
  if(view()==='search')bindSearch(n);
  if(view()==='sleep')bindTimer(n);
  if(view()==='flow')positionFlow(n);
  if(view()==='now')bindNow(n);
  if(view()==='home')positionHome(n);
  bindFeature(n);
  if(view()==='lyrics'){state.lastLyric=-1;state.lyricUntil=0}
}
export function paint(direction='',skipSave=false){
  const mark=++renderMark;
  if(!skipSave)saveScroll();
  const old=pages.lastElementChild,anchor=swConsumeLaunch(old);
  if(pageTween){pageTween.cancel();pageTween=null}
  let fresh=createPage();
  if(direction&&old&&!motion.matches&&!state.locked){
    pages.replaceChildren(old);old.classList.add('under');old.inert=true;
    pages.append(fresh);
    const reverse=direction==='back'||direction==='down',vertical=direction==='up'||direction==='down';
    let enter=vertical?'translateY(100%)':'translateX(100%)',under=vertical?'translateY(-6%)':'translateX(-24%)';
    if(reverse){old.style.zIndex='2';fresh.style.zIndex='1'}else{old.style.zIndex='1';fresh.style.zIndex='2'}
    const dur=direction==='fade'?durations.quick:durations.standard;
    const a=direction==='fade'?[{opacity:.05},{opacity:1}]:[
      {transform:reverse?under:enter,opacity:reverse?.58:1},{transform:'none',opacity:1}];
    const b=direction==='fade'?[{opacity:1},{opacity:0}]:[{transform:'none',opacity:1},{transform:reverse?enter:under,opacity:reverse?1:.55}];
    if(anchor&&!reverse){
      pageTween=swAnimateLaunch(old,fresh,anchor);
    }else{
      if(direction!=='fade')flowMotion4(old,fresh,a,b,reverse);
      const away=anim(old,b,dur,curves.exit);
      if(away)away.onfinish=()=>old.remove();
      pageTween=anim(fresh,a,dur,curves.standard);
    }
    if(pageTween)pageTween.onfinish=()=>{if(mark===renderMark){old.remove();fresh.style.zIndex='';pageTween=null}};
  }else pages.replaceChildren(fresh);
  bindPage(fresh);drawOverlay();syncView();fire('render',fresh);
}
export function drawOverlay(){
  layer.innerHTML=state.off?'':state.locked?lockScreen():state.overlay?overlayContent():'';
  $$('input[type=range]',layer).forEach(paintRange);attachKeyboard4();
}
