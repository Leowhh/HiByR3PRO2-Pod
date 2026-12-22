/**
 * core/playback.ts
 * 由 legacy/index.html 拆分：原行 3145-3303
 */
import { onAudioError, player, restartDemo, startSource, stopSource } from '@/engine/core/audio-engine';
import { softStop } from '@/engine/core/audio-mix';
import { $, constrain, fire, on } from '@/engine/core/dom';
import { crcId } from '@/engine/core/files';
import { crossBoundary, jumpEnabled } from '@/engine/core/folder-playback';
import { adoptDeck, cancelBlend, continuousScope, incoming, keepPosition, saveLong, setIncoming, successor } from '@/engine/core/media-deck';
import { isSpoken } from '@/engine/core/music-model';
import { keep, restored4 } from '@/engine/core/persistence';
import { reachSleepEnd } from '@/engine/core/system-prefs';
import { byId } from '@/engine/data/demo-library';
import { listenCount4 } from '@/engine/device/board';
import { refreshTrack } from '@/engine/overlays/layer';
import { rewindSegment } from '@/engine/overlays/quick-actions';
import { keys } from '@/engine/stage/index';
import { cfg, current, state, whenever } from '@/engine/state/store';
import { toast } from '@/engine/ui/kit';
import { paint, progress, syncPlay } from '@/engine/ui/render';
import { savePoint, savePrefs } from '@/engine/core/save';

export function elapsed(){
  const t=current();
  if(!state.playing)return state.pos;
  if(!t.demo)return constrain(player.currentTime-(t.starts||0),0,t.len||1e8);
  return constrain(state.pos+(whenever()-state.clock)*speedRate(),0,t.len);
}
export const modes=['顺序播放','列表循环','单曲循环'];
export function shuffled(items){
  const pool=items.slice();
  for(let i=pool.length-1;i>0;i--){let j=Math.floor(Math.random()*(i+1));[pool[i],pool[j]]=[pool[j],pool[i]]}
  return pool
}
// Materialise one order, consumed by playback, queue, cover neighbours and persistence.
export function randomize(ids,first){
  const rest=ids.filter(i=>i!==first);
  return [first,...shuffled(rest)]
}
export function stepId(dir=1){
  const q=state.list,n=q.length,idx=Math.max(0,q.indexOf(state.cur));
  return q[(idx+dir+n)%n]||state.cur;
}
export function newQueue(ids,source,first=ids[0]){
  state.continuation=continuousScope(ids,source);if(!incoming?.commit)cancelBlend();
  state.base=ids.slice();state.list=cfg.random&&!isSpoken(byId.get(first))?randomize(ids,first):ids.slice();
  state.prevRound4=state.forwardRound4=null;state.source=source;state.played=[];state.extra=[];state.cycle=null;
}
export function setRandom(on,mode=cfg.randomMode){
  cancelBlend();state.prevRound4=state.forwardRound4=null;cfg.random=on;cfg.randomMode=mode;
  const pins=state.extra.filter(id=>id!==state.cur&&state.list.includes(id));
  let pool=state.base.filter(id=>!pins.includes(id));
  if(!pool.includes(state.cur))pool.unshift(state.cur);
  state.list=on?randomize(pool,state.cur):pool;
  state.list.splice(state.list.indexOf(state.cur)+1,0,...pins);
  state.extra=pins;state.cycle=null;state.played=[];savePoint();
}
export function setTrack(id,auto,dir=0){
  if(!byId.has(id))return;
  const wasPlaying=state.playing;
  fire('leavingTrack',id);saveLong();
  const staged=incoming?.commit&&incoming.id===id?incoming:null;if(staged)setIncoming(null);
  stopSource();state.token++;state.scrub=null;state.pausedTrack=null;state.cur=id;state.pos=keepPosition(current())?constrain(cfg.longPositions[id]||0,0,current().len-.03):0;state.playing=false;state.clock=whenever();state.countStart=null;state.counted=null;
  state.tools=false;state.lyricUntil=0;state.lastLyric=-1;state.nextReserve=null;
  if(state.extra.includes(id))state.extra=state.extra.filter(v=>v!==id);
  fire('track',current());
  if(staged)adoptDeck(staged,current());else if(auto)startSource(!wasPlaying);
  state.orderEdit=false;
  savePoint();refreshTrack(dir);
}
export function step(dir,auto=true){
  if(dir===1&&jumpEnabled()&&crossBoundary(auto))return;
  if(fire('step',dir,auto))return;
  const id=stepId(dir);
  if(cfg.random){if(dir>0)state.played.push(state.cur);else state.played.pop()}
  setTrack(id,auto,dir);
}
export function toggle(){
  if(fire('toggle'))return;
  if(!state.playing){
    if(state.pos>=current().len-.03)state.pos=0;
    startSource(true);
  }else{
    countListen();state.pos=elapsed();if(state.countStart!=null)state.counted=null;state.countStart=null;state.playing=false;state.pausedTrack=state.cur;state.token++;softStop();
  }
  syncPlay();progress(true);savePoint();
}
export function seek(sec){
  cancelBlend();
  const t=current();
  state.pos=constrain(sec,0,Math.max(0,t.len-.015));state.clock=whenever();
  if(t.demo){if(state.playing)restartDemo()}
  else {try{player.currentTime=state.pos+(t.starts||0)}catch{}}
  state.lastLyric=-1;progress(true);savePoint();
}
export function finished(){
  if(!state.playing)return;
  if(rewindSegment())return;
  countListen(true);
  if(state.sleepEnd){sleepNow();return}
  if(fire('ended'))return;
  if(isSpoken(current())&&state.list.at(-1)===state.cur){state.pos=0;state.playing=false;stopSource();syncPlay();savePoint();progress(true);return}
  if(!isSpoken(current())&&cfg.loop===2){seek(0);if(!current().demo)player.play().catch(onAudioError);return}
  if(incoming&&incoming.id===successor()?.id)incoming.commit=true;
  if(jumpEnabled()){
    if(crossBoundary(true))return;
    state.pos=0;state.playing=false;stopSource();syncPlay();savePoint();progress(true);return
  }
  if(!cfg.loop&&!cfg.random&&!state.extra.length&&state.list.at(-1)===state.cur){
    state.pos=0;state.playing=false;stopSource();syncPlay();savePoint();progress(true);return;
  }
  step(1)
}
export function sleepNow(){reachSleepEnd()}
export function nextInLine(id){queueTracks([id],true)}
export function queueTracks(ids,front){
  const selected=[...new Set(ids.filter(k=>k!==state.cur&&byId.has(k)))];
  if(!selected.length){toast('正在播放这首歌');return}
  state.continuation=null;cancelBlend();
  const old=state.list.slice(),base=state.base.slice(),batch=state.extra.slice(),from=state.cur;
  const wanted=new Set(selected),relocate=q=>{
    const dest=q.filter(i=>!wanted.has(i));
    dest.splice(front?dest.indexOf(from)+1:dest.length,0,...selected);
    return dest;
  };
  state.prevRound4=state.forwardRound4=null;state.list=relocate(old);state.base=relocate(base);state.extra=batch.filter(i=>!wanted.has(i));
  if(front)state.extra.unshift(...selected);
  state.cycle=null;savePoint();paint();
  toast(front?(selected.length>1?'接着播放 '+selected.length+' 首':'已设为下一首'):'已移至队尾',()=>{
    if(from!==state.cur)return;
    state.list=old;state.base=base;state.extra=batch;savePoint();paint()
  })
}
export function speedRate(){return isSpoken(current())?cfg.spokenSpeed:cfg.speed||1}
export function countListen(finish=false){
  listenCount4(finish)
}
// Bounded, local-only content matching for renamed files. Never pick one of two equal candidates.
export async function localKey(f,path){
  const id='l'+crcId(path.normalize('NFC')+'|'+f.size);
  if(!globalThis.crypto?.subtle||f.size>48*1024*1024)return id;
  try{
    const digest=await crypto.subtle.digest('SHA-256',await f.arrayBuffer());
    const stamp=Array.from(new Uint8Array(digest).slice(0,16),b=>b.toString(16).padStart(2,'0')).join('');
    return id+'_'+stamp
  }catch{return id}
}
export function signature(id){
  return /^l[0-9a-z]+_([a-f0-9]{32}(?:c\d+)?)$/.exec(id)?.[1]
}
export function references(ids){
  const groups=new Map();
  for(const id of new Set(ids)){
    const stamp=signature(id);if(!stamp)continue;
    groups.set(stamp,groups.has(stamp)?null:id)
  }
  return groups
}
export function reconnectLocal(){
  const last=restored4('fileResume');
  const before=references([...cfg.favorites,...cfg.lists.flatMap(p=>p.ids),...Object.keys(cfg.ratings),...Object.keys(cfg.stats),...Object.keys(cfg.longPositions),...Object.keys(cfg.localModes),...Object.keys(cfg.marks),...Object.keys(cfg.lineOffsets||{}),...(last?.list||[])]);
  const after=references(byId.keys()),changes=new Map();
  for(const [stamp,old] of before){
    const next=after.get(stamp);
    if(old&&next&&next!==old&&!byId.has(old))changes.set(old,next);
  }
  if(!changes.size)return 0;
  const relink=id=>changes.get(id)||id;
  cfg.favorites=cfg.favorites.map(relink);
  cfg.lists.forEach(s=>s.ids=s.ids.map(relink));
  for(const map of [cfg.ratings,cfg.stats,cfg.lineOffsets,cfg.longPositions,cfg.marks,cfg.listenBySong,cfg.localModes].filter(Boolean)){
    for(const [old,id] of changes)if(old in map){map[id]=map[old];delete map[old]}
  }
  if(last){
    for(const k of ['list','base','pins'])if(last[k])last[k]=last[k].map(relink);
    last.cur=relink(last.cur);delete last.rev;keep('fileResume',last)
  }
  savePrefs();return changes.size
}

// File objects never leave the browser. Metadata work is bounded; audio itself streams from a Blob URL.
