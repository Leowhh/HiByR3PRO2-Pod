/**
 * core/actions.ts
 * 由 legacy/index.html 拆分：原行 4205-4423
 */
import { closeTurned4 } from '@/engine/core/album-deck';
import { heartbeat, updateSound } from '@/engine/core/audio-engine';
import { signalUse, sourceAction } from '@/engine/core/device-tick';
import { updateWarmth, warmthLabel4 } from '@/engine/core/display';
import { $, $$, el, fire, motion, screen } from '@/engine/core/dom';
import { sorts } from '@/engine/core/library';
import { cancelBlend } from '@/engine/core/media-deck';
import { groupTracks, isSpoken, visibleMusic } from '@/engine/core/music-model';
import { modes, newQueue, nextInLine, seek, setRandom, setTrack, step, toggle } from '@/engine/core/playback';
import { boot4 } from '@/engine/core/power';
import { switchOutput } from '@/engine/core/prefs-model';
import { proSlider } from '@/engine/core/pro-settings';
import { removeCurrent4, restartGuard4 } from '@/engine/core/queue-model';
import { keepTonePanel, toneAction, toneSlider } from '@/engine/core/tone';
import { cancelComposition4 } from '@/engine/core/typing';
import { usbDacActive } from '@/engine/core/usb';
import { byId } from '@/engine/data/demo-library';
import { presets } from '@/engine/data/tone-presets';
import { board } from '@/engine/device/board';
import { endReceive4, restoreWired4, stopShare4 } from '@/engine/device/wireless';
import { featureAction } from '@/engine/overlays/feature';
import { favorite, openLayer, paintRange, setTools } from '@/engine/overlays/layer';
import { commitList } from '@/engine/overlays/lists';
import { extraAction } from '@/engine/overlays/queue';
import { afterLibraryPick } from '@/engine/overlays/quick-actions';
import { preferenceAction } from '@/engine/overlays/settings';
import { deskAction } from '@/engine/screens/apps';
import { timerValue } from '@/engine/screens/clock';
import { updateBand } from '@/engine/screens/eq';
import { switchTab5 } from '@/engine/screens/library';
import { resyncLyric } from '@/engine/screens/lyrics';
import { renderResults, storeQuery } from '@/engine/screens/search';
import { flash } from '@/engine/stage/index';
import { cfg, current, lyricNudge, scene, state, view } from '@/engine/state/store';
import { clearToast, toast, undoAction, volume } from '@/engine/ui/kit';
import { back, closeOverlay, goHome, navigate, remember } from '@/engine/ui/nav';
import { clockTick, drawOverlay, paint, progress, renderStatus, syncView } from '@/engine/ui/render';
import { slider } from '@/engine/ui/rows';
import { savePoint, savePrefs } from '@/engine/core/save';

export function power(){
  if(fire('power'))return;
  signalUse();if(state.shutdown){state.pausedTrack=null;state.shutdown=false;state.off=false;state.locked=false;goHome();boot4();return}
  state.off=!state.off;state.locked=true;
  remember();paint();
}
export function unlock(){
  state.locked=false;state.off=false;drawOverlay();syncView();
}
export function showNow(){
  if(view()==='now')return;
  const i=state.stack.map(p=>p.id).lastIndexOf('now');
  if(i>=0&&['lyrics','queue','info'].includes(view())){
    remember();state.stack.length=i+1;paint('down',true);return
  }
  navigate('now');
}
export function toLibrary(tab){
  const last=state.stack.at(-2);
  if(view()==='now'&&!tab&&['library','group','search','favorites','local'].includes(last?.id)){back('down');return}
  const next=tab||state.lastTab||'songs';
  if(view()==='library'){switchTab5(next);return}
  navigate('library',{tab:next},'forward');state.lastTab=next;
}
export function showLink(t,tab){
  const scope=groupTracks(tab,visibleMusic().some(x=>x.id===t.id)?visibleMusic():[t]).find(g=>g.tracks.includes(t.id));if(!scope)return;
  if(view()==='group'&&scene().info.name===scope.name)return;
  navigate('group',{info:scope})
}
export function getSourceName(){
  return view()==='library'&&scene().tab==='folders'?scene().dir4||'文件夹':view()==='shelf'?scene().label:view()==='group'?scene().info.name:view()==='search'?'搜索 · '+state.query.trim():view()==='favorites'?'我喜欢':view()==='local'?'本次导入':'全部歌曲'
}
export function choosePlay(id,shuffle){
  if(view()==='search')storeQuery();
  const ids=state.filtered;
  if(!ids.includes(id))return;
  if(shuffle!==undefined){cfg.random=shuffle;if(shuffle)cfg.loop=0;savePrefs()}
  const same=id===state.cur&&shuffle===undefined;
  if(!same){newQueue(ids,getSourceName(),id);setTrack(id,true)}
  else if(state.source!==getSourceName()||state.base.length!==ids.length||ids.some((id,i)=>state.base[i]!==id)){
    newQueue(ids,getSourceName(),id);savePoint()
  }
  if(same&&!state.playing)toggle();closeTurned4();afterLibraryPick();
}
export function modeChange(msg){
  savePrefs();state.nextReserve=null;
  if(view()==='now'){
    const visible=state.tools;paint();state.tools=visible;setTools();
  }else paint();
  toast(msg,null,1050)
}
export let guardTime=-10000;
export function onHardware(act){
  if(act==='power')return power();
  signalUse();
  if(state.shutdown)return;
  if(fire('key',act))return;
  if(state.off&&cfg.wakeKeys){state.off=false;paint();return}
  if(state.locked&&cfg.lockKeys&&['prev','next','play'].includes(act))return;
  if(state.off&&cfg.guard&&act.startsWith('vol')){
    const stamp=performance.now(),tooEarly=stamp-guardTime>1100;
    guardTime=stamp;
    if(tooEarly){flash(act);return}
  }

  if(restartGuard4(act))return;
  if(act==='play')toggle();
  if(act==='prev')step(-1);
  if(act==='next')step(1);
  if(act==='volup')volume(cfg.vol+[1,2,5][cfg.volStep]);
  if(act==='voldown')volume(cfg.vol-[1,2,5][cfg.volStep]);
}
export function tap(value){
  if(!value)return;
  const sep=value.indexOf(':'),k=sep===-1?value:value.slice(0,sep),arg=sep===-1?'':value.slice(sep+1);
  const id=arg||state.cur,t=byId.get(id)||current();
  signalUse();if(k==='power'){power();return}
  if(state.off)return;
  if(state.locked&&state.overlay!=='shutting4'){
    if(k==='unlock')unlock();else if(k==='swipeOnly')toast('在锁屏上向上滑动');else if(k==='next'||k==='prev'||k==='play'){if(cfg.lockKeys)toast('已锁定播放键');else onHardware(k)}return
  }
  if(keepTonePanel(k,arg))return;
  if(k==='listSubmit'){commitList();return}
  if(k==='undo'){
    const handle=undoAction;clearToast();if(handle)handle();return
  }
  clearToast();
  if(k==='close'){closeOverlay(true);return}
  const previousShade=state.shade;
  if(k==='submit4'&&state.overlay==='entry4')previousShade.read=el('form4').value.trim();
  if(state.overlay==='quick'&&['play','next','prev'].includes(k)){
    onHardware(k);drawOverlay();return
  }
  if(state.overlay&&k!=='flip')closeOverlay();
  if(fire('action',k,arg,previousShade))return;
  if(deskAction(k,arg)||preferenceAction(k,arg,previousShade)||featureAction(k,arg,previousShade)||toneAction(k,arg,previousShade)||sourceAction(k,arg,previousShade))return;
  if(extraAction(k,arg,previousShade))return;
  switch(k){
    case 'play':case 'next':case 'prev':onHardware(k);break;
    case 'holdPlay':tap([isSpoken(current())?'chapterMenu':'trackmenu',isSpoken(current())?'saveMark':'favorite','eqOpen4','sleep'][cfg.holdStyle]);break;
    case 'home':goHome();break;
    case 'back':back();break;
    case 'now':showNow();break;
    case 'library':toLibrary();break;
    case 'folders':toLibrary('folders');break;
    case 'eq':tap('eqOpen4');break;
    case 'queue':case 'favorites':case 'lyrics':case 'settings':case 'clock':case 'display':case 'sleep':case 'local':case 'about':
      navigate(k,{},k==='lyrics'?'up':'forward');break;
    case 'info':navigate('info',{track:t.id});break;
    case 'trackmenu':openLayer('playing5',state.cur);break;
    case 'songmenu':openLayer('song',id);break;
    case 'quick':case 'preamp':case 'sort':case 'mode':openLayer(k);break;
    case 'sortQueue':openLayer('queueTools');break;
    case 'favorite':favorite(id);break;
    case 'album':showLink(t,'albums');break;
    case 'artist':showLink(t,'artists');break;
    case 'insert':nextInLine(t.id);break;
    case 'remove':{
      if(id===state.cur){removeCurrent4();break}
      state.prevRound4=state.forwardRound4=null;state.continuation=null;cancelBlend();const original=state.list.slice(),extras=state.extra.slice(),base=state.base.slice();
      state.list=state.list.filter(i=>i!==id);state.base=state.base.filter(i=>i!==id);state.extra=state.extra.filter(i=>i!==id);
      state.played=state.played.filter(i=>i!==id);paint();savePoint();
      toast('已从队列移除',()=>{state.list=original;state.base=base;state.extra=extras;savePoint();paint()});break;
    }
    case 'tools':state.tools=!state.tools;setTools();break;
    case 'shuffle':
      cfg.loop=0;setRandom(!cfg.random,'song');modeChange(cfg.random?'随机播放':'顺序播放');break;
    case 'repeat':case 'loop':
      if(cfg.random)setRandom(false,'song');cfg.loop=k==='loop'?+arg:(cfg.loop+1)%3;modeChange(modes[cfg.loop]);break;
    case 'line':seek(state.lines[+arg].time-lyricNudge());resyncLyric();if(!state.playing)toggle();break;
    case 'resync':resyncLyric();break;
    case 'order':cfg.sort=+arg;scene().y=0;savePrefs();paint('fade',true);toast('按'+sorts[cfg.sort]+'排序');break;
    case 'grid':state.albumMode=state.albumMode==='grid'?'list':'grid';cfg.albumView=state.albumMode==='list'?1:0;savePrefs();scene().y=0;paint('fade',true);break;
    case 'tab':switchTab5(arg);break;
    case 'group':navigate('group',{info:state.groupItems[+arg]});break;
    case 'search':state.query='';state.kb=true;navigate('search');break;
    case 'all':case 'mixall':{
      const n=state.filtered.length;if(!n)break;
      const m=k==='mixall';choosePlay(state.filtered[m?Math.floor(Math.random()*n):0],m);break
    }
    case 'select':choosePlay(id);break;
    case 'inqueue':
      if(id!==state.cur)setTrack(id,true);else if(!state.playing)toggle();
      showNow();break;
    case 'backSource':{
      const i=state.stack.findLastIndex(p=>['library','group','search','local','favorites'].includes(p.id));
      if(i<0)toLibrary();else{remember();state.stack.length=i+1;paint('back',true)}
      break
    }
    case 'type':case 'space':case 'del':case 'clearQ':case 'tryquery':case 'history':{
      const n=el('query');
      if(k==='clearQ'){cancelComposition4(n);n.value=''}
      else if(k==='tryquery')n.value=arg==='397'?'397':'dzq';
      else if(k==='history')n.value=cfg.history[+arg]||'';
      else{
        const start=n.selectionStart,end=n.selectionEnd;
        if(k==='del'){n.setRangeText('',start===end?Math.max(0,start-1):start,end,'end')}
        else if(n.value.length<80)n.setRangeText(k==='space'?' ':arg,start,end,'end')
      }
      state.query=n.value;renderResults();
      if(k==='history'){storeQuery();state.kb=false;paint()}
      else{n.focus({preventScroll:true})}
      break
    }
    case 'searchGo':storeQuery();
    case 'hidekb':state.kb=false;paint();break;
    case 'showkb':state.kb=!state.kb;paint();break;
    case 'removeHistory':cfg.history.splice(+arg,1);savePrefs();renderResults();break;
    case 'clearHistory':cfg.history=[];savePrefs();renderResults();break;
    case 'import':el('files').click();break;
    case 'eqSwitch':cfg.peqOn=false;cfg.eqOn=!cfg.eqOn;savePrefs();updateSound();paint();break;
    case 'eqReset':case 'preset':cfg.peqOn=false;cfg.gains=[...presets[arg||'平直']];cfg.eqOn=true;savePrefs();updateSound();paint();break;
    case 'gain':cfg.preamp=+arg;savePrefs();updateSound();paint();break;
    case 'theme':cfg.light=!cfg.light;savePrefs();paint();break;
    case 'hourmode':cfg.twelve=!cfg.twelve;savePrefs();paint();break;
    case 'face':cfg.clockFace=1-cfg.clockFace;savePrefs();paint('fade');break;
    case 'net':case 'bt':navigate('connection',{channel:k});break;
    case 'flip':
      if(arg==='bt'&&cfg.bt){
        if(board.receive)endReceive4(false);
        if(cfg.output==='蓝牙')restoreWired4()
      }
      if(arg==='net'&&cfg.net)stopShare4();
      cfg[arg]=!cfg[arg];
      if(arg==='bt'&&cfg.bt&&cfg.autoBT&&cfg.lastPeer&&!usbDacActive())switchOutput('蓝牙',cfg.lastPeer);
      if(arg==='net')cfg.wifi=cfg.net?(cfg.knownWifi4[0]||''):'';
      savePrefs();
      if(state.overlay==='quick'){drawOverlay();syncView();toast(cfg[arg]?'已模拟开启':'已模拟关闭',null,900)}else paint();break;
    case 'wheel':{
      const [part,n]=arg.split(',');const w=$('.snap[data-wheel="'+part+'"]',screen);w.scrollTo({top:+n*46,behavior:motion.matches?'instant':'smooth'});break}
    case 'startSleep':case 'stopSleep':case 'sleepEnd':{
      const minutes=timerValue();
      if(k==='startSleep'&&minutes===0){toast('请先设定时长');break}
      if(minutes)state.sleepMin=minutes;
      state.sleepAt=k==='startSleep'?Date.now()+minutes*60000:0;state.sleepEnd=k==='sleepEnd';
      paint();toast(k==='stopSleep'?'已取消定时':k==='startSleep'?minutes+' 分钟后'+(cfg.sleepAction?'关机':'停止'):'本曲结束时'+(cfg.sleepAction?'关机':'停止'));break}
    case 'shutdown':
      if(state.playing)toggle();
      state.off=true;state.locked=true;state.shutdown=true;state.sleepAt=0;state.sleepEnd=false;paint();break;
  }
}

screen.addEventListener('input',event=>{
  const n=event.target;if(!n.matches('input[type="range"]'))return;
  const key=n.dataset.slider,v=+n.value;paintRange(n);
  if(key==='volume')volume(v,false);
  if(['warm','fadeSeconds'].includes(key)){cfg[key]=v;updateWarmth();savePrefs();$$('[data-val="'+key+'"]',screen).forEach(b=>b.textContent=key==='warm'?warmthLabel4(v):v+' 秒')}
  if(toneSlider(key,v,n))return;
  if(proSlider(n,key,v))return;
  if(key==='brightness'){
    cfg.bright=v;el('dim').style.opacity=(100-v)*.005;
    $$('[data-val="brightness"]',screen).forEach(s=>s.textContent=v);savePrefs();
  }
  if(key.startsWith('eq'))updateBand(+key.at(-1),v,true)
});
setInterval(heartbeat,100);
setInterval(()=>{clockTick();if(new Date().getSeconds()===0)renderStatus()},1000);
window.addEventListener('pagehide',savePoint);
document.addEventListener('visibilitychange',()=>{if(document.hidden)savePoint();else{renderStatus();clockTick();heartbeat();progress(true)}});

