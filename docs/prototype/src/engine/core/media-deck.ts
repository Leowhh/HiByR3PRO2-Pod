/**
 * core/media-deck.ts
 * 由 legacy/index.html 拆分：原行 5843-5957
 */
import { ac, bus, musicStep, newBus, onAudioError, player, preGain, scheduled, setBus, setPlayer, setScheduled, updateSound } from '@/engine/core/audio-engine';
import { constrain, fire } from '@/engine/core/dom';
import { jumpEnabled, nextCollection } from '@/engine/core/folder-playback';
import { groupKey, isSpoken } from '@/engine/core/music-model';
import { elapsed, finished, speedRate, stepId } from '@/engine/core/playback';
import { parentPath4 } from '@/engine/core/scan';
import { byId } from '@/engine/data/demo-library';
import { isPlan } from '@/engine/device/board';
import { cfg, current, scene, state, whenever } from '@/engine/state/store';

// Keep one preloaded deck. It becomes the live deck only if it is still the expected successor.
// Hand-off is subject to the browser's media scheduling, never promised to be sample exact.
export let incoming=null,mediaGain=null;
// 跨模块写入通过 setter 完成：ESM 的 import 绑定只读。
export const setIncoming=(v)=>{incoming=v};
export const setMediaGain=(v)=>{mediaGain=v};
export function makeMediaGain(elm){
 const n=ac.createGain();ac.createMediaElementSource(elm).connect(n).connect(preGain);return n
}
export function mediaEnded(event){
 if(event.target===player&&!current().demo&&player.ended&&state.playing)finished()
}
export function detachDeck(deck){
 if(!deck)return;
 if(deck.elm){
  deck.elm.removeEventListener('ended',mediaEnded);deck.elm.pause();deck.elm.removeAttribute('src');deck.elm.load()
 }
 deck.gain?.disconnect();if(deck.inst){deck.inst.returnGain.disconnect();deck.inst.echo.disconnect()}
}
export function liveLevel(){
 const t=current();return [t.demo?bus?.gain:mediaGain,t.demo?.78:1]
}
export function cancelBlend(){
 if(!incoming)return;
 const d=incoming;setIncoming(null);
 detachDeck(d);
 const [n,level]=liveLevel();if(n&&ac)n.gain.setTargetAtTime(level,ac.currentTime,.018)
}
export function successor(){
 if(state.compareLoop||state.segment?.b||state.sleepEnd||cfg.loop===2)return null;
 if(jumpEnabled())return cfg.gap&&current().len-elapsed()<Math.max(4,cfg.gap===2?cfg.fadeSeconds+2:4)*speedRate()?byId.get(nextCollection()?.tracks[0]):null;
 if(state.list.length<2||!cfg.loop&&!cfg.random&&state.list.at(-1)===state.cur)return null;
 return byId.get(stepId(1))
}
export function reserveTrack(t){
 const d={id:t.id,time:0,staged:false,level:t.demo?.78:1};
 if(t.demo){
  d.inst=newBus();d.gain=d.inst.gain;d.tick=0;
  d.unit=60/speedRate()/[84,74,91,72,105,82,88,78,109][t.art??2]/4
 }else{
  const elm=d.elm=new Audio();elm.preload='auto';d.gain=makeMediaGain(elm);
  elm.addEventListener('loadedmetadata',()=>{if(incoming===d&&t.starts)elm.currentTime=t.starts},{once:true});
  elm.addEventListener('error',()=>{if(incoming===d){cancelBlend();state.skipPrefetch=state.token}},{once:true});
  elm.src=t.url;elm.playbackRate=speedRate();elm.load()
 }
 d.gain.gain.value=0;return d
}
export function feedNext(d,t){
 const live=bus;setBus(d.inst);
 try{
   while(d.time+d.unit*d.tick<ac.currentTime+.38){
     musicStep(t,d.tick,Math.max(ac.currentTime+.002,d.time+d.tick*d.unit),d.unit);d.tick++
   }
 }finally{setBus(live)}
}
export function mixTail(){
 const next=successor();
 if(!isPlan()||!cfg.gap||!next||!ac||fire('queueOffline',next)||isSpoken(current())||isSpoken(next)||state.scrub!=null||state.skipPrefetch===state.token){cancelBlend();return}
 const seconds=(current().len-elapsed())/speedRate();
 const fade=cfg.gap===2?Math.min(cfg.fadeSeconds,current().len/(2*speedRate()),next.len/(2*speedRate())):0;
 if(incoming&&incoming.id!==next.id)cancelBlend();
 if(seconds>Math.max(3,fade+1.5))return;
 if(!incoming)incoming=reserveTrack(next);
 const d=incoming;
 if(seconds>fade||fade<.08)return;
 if(!d.staged){
   if(d.elm&&d.elm.readyState<2)return;
   d.staged=true;d.time=ac.currentTime;
   if(d.elm)d.elm.play().catch(()=>{if(incoming===d){cancelBlend();state.skipPrefetch=state.token}})
 }
 if(d.inst)feedNext(d,next);
 const f=constrain(1-seconds/fade,0,1),[node,vol]=liveLevel();
 if(node)node.gain.setTargetAtTime((1-f)*vol,ac.currentTime,.04);
 d.gain.gain.setTargetAtTime(f*d.level,ac.currentTime,.04)
}
export function adoptDeck(d,t){
 state.counted=t.id;state.countStart=whenever();state.clock=whenever();state.playing=true;
 d.gain.gain.setTargetAtTime(d.level,ac.currentTime,.015);
 if(t.demo){
   setBus(d.inst);state.pos=d.staged?(ac.currentTime-d.time)*speedRate():0;
   d.time=d.staged?d.time:ac.currentTime+.015;
   const fill=()=>{if(state.playing&&t===current()&&bus===d.inst)feedNext(d,t)};
   fill();setScheduled(setInterval(fill,100))
 }else{
   player.removeEventListener('ended',mediaEnded);player.pause();player.removeAttribute('src');player.load();mediaGain.disconnect();
   setPlayer(d.elm);setMediaGain(d.gain);player.addEventListener('ended',mediaEnded);
   if(!d.staged){
    const token=state.token;if(t.starts)try{player.currentTime=t.starts}catch{}
    player.play().catch(e=>{if(token===state.token&&e.name!=='AbortError')onAudioError()})
   }
   state.pos=elapsed()
 }
 updateSound()
}
export function continuousScope(ids,source){
 const sc=scene(),g=sc.id==='group'?sc.info:sc.id==='flow'?state.groupItems[sc.idx]:null;
 if(sc.id==='library'&&sc.tab==='folders'&&ids.length&&ids.every(id=>parentPath4(byId.get(id)?.path)===(sc.dir4||'')))return {tab:'folders',key:sc.dir4||''};
 if(!g||!['albums','folders'].includes(g.tab)||ids.length!==g.tracks.length||ids.some((id,i)=>id!==g.tracks[i]))return null;
 return {tab:g.tab,key:g.tab==='folders'?parentPath4(byId.get(ids[0]).path):groupKey(g)}
}
export const keepPosition=t=>!!(isSpoken(t)||!t.demo&&cfg.longMin&&t.len>=[0,5,10,20,30,60][cfg.longMin]*60);
export function saveLong(){
 const t=current();if(!keepPosition(t))return;
 const v=elapsed();if(v>=t.len-.35||v<.3)delete cfg.longPositions[t.id];else cfg.longPositions[t.id]=v;
}
export let lastPulse=0,oldId='';
export function clockListening(){
 const time=whenever(),diff=time-lastPulse;lastPulse=time;
 if(!state.playing){oldId='';return}
 const t=current();
 if(oldId===t.id&&diff<5&&diff>0&&(t.demo||!player.paused&&player.readyState>1)){
  const day=new Date().toDateString();cfg.listenDays[day]=(cfg.listenDays[day]||0)+diff;cfg.listenBySong[t.id]=(cfg.listenBySong[t.id]||0)+diff;cfg.listenTotal+=diff
 }
 oldId=t.id
}



