/**
 * core/folder-playback.ts
 * 由 legacy/index.html 拆分：原行 11652-11705
 */
import { sortCN } from '@/engine/core/library';
import { keepPosition } from '@/engine/core/media-deck';
import { groupKey, isSpoken, visibleMusic } from '@/engine/core/music-model';
import { newQueue, setTrack, toggle } from '@/engine/core/playback';
import { headphones } from '@/engine/core/pro-settings';
import { parentPath4, within4 } from '@/engine/core/scan';
import { albumsInOrder } from '@/engine/screens/flow';
import { keys } from '@/engine/stage/index';
import { cfg, current, state } from '@/engine/state/store';
import { toast, volume } from '@/engine/ui/kit';
import { paint } from '@/engine/ui/render';
import { savePoint } from '@/engine/core/save';

// A folder scope contains the songs at its own level. A long-press play-all also includes its children.
export function folderPlaybackGroups(){
 const dir=new Map(),sort=(a,b)=>sortCN.compare(a,b)||a.localeCompare(b);
 for(const t of visibleMusic()){
  const key=parentPath4(t.path);if(!dir.has(key))dir.set(key,[]);
  dir.get(key).push(t)
 }
 const ordered=[...dir.keys()].sort((a,b)=>{
  const left=a?a.split('/'):[],right=b?b.split('/'):[];
  for(let i=0;i<Math.min(left.length,right.length);i++){const cmp=sort(left[i],right[i]);if(cmp)return cmp}
  return left.length-right.length
 });
 return ordered.map(path=>({tab:'folders',key:path,name:path.split('/').pop()||'文件夹',tracks:dir.get(path).sort((a,b)=>sort(a.path,b.path)).map(t=>t.id)}))
}
export function nextCollection(){
 const sc=state.continuation;
 if(!sc||state.extra.length||isSpoken(current())||state.list.at(-1)!==state.cur)return null;
 if(sc.tab==='folders'&&cfg.folderSkip){
  const groups=folderPlaybackGroups();
  let i=sc.tree?groups.findLastIndex(g=>within4(g.key,sc.key)):groups.findIndex(g=>g.key===sc.key);
  if(i>=0)return groups[i+1]||null
 }
 if(sc.tab==='albums'&&cfg.albumSkip){
  const groups=albumsInOrder(),i=groups.findIndex(g=>groupKey(g)===sc.key);
  if(i>=0)return groups[i+1]||null
 }
 return null
}
export function jumpEnabled(){
 const sc=state.continuation;
 return !!(sc&&!isSpoken(current())&&state.list.at(-1)===state.cur&&!state.extra.length&&
   (sc.tab==='albums'&&cfg.albumSkip||sc.tab==='folders'&&cfg.folderSkip))
}
export function crossBoundary(auto){
 const g=nextCollection();if(!g)return false;
 const first=g.tracks[0];newQueue(g.tracks,g.name,first);
 state.continuation={tab:g.tab,key:groupKey(g)};setTrack(first,auto,1);toast(g.name);
 return true
}
export function restartAfterShutdown(){
 const shouldPlay=state.restartMusic&&cfg.bootPlay&&cfg.resumeMode!==0;
 state.restartMusic=false;
 if(headphones()&&cfg.bootFixed)volume(Math.min(cfg.bootVolume,cfg.limit),false);
 if(!cfg.resumeMode){
  const pool=visibleMusic().map(t=>t.id);
  if(pool.length){
   state.continuation=null;newQueue(pool,'全部歌曲');setTrack(pool[0],false)
  }
  state.pos=0
 }else if(cfg.resumeMode===1&&!keepPosition(current()))state.pos=0;
 if(shouldPlay&&!state.playing)toggle();else{savePoint();paint()}
}

