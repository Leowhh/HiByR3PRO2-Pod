/**
 * core/album-deck.ts
 * 由 legacy/index.html 拆分：原行 8067-8247
 */
import { tap } from '@/engine/core/actions';
import { monitorArt4 } from '@/engine/core/artwork';
import { $, constrain, esc, on, pages } from '@/engine/core/dom';
import { byDisplay4, dateOrder4 } from '@/engine/core/library-nav';
import { initial, listFor } from '@/engine/core/library';
import { groupScore, groupTracks, nameParts } from '@/engine/core/music-model';
import { addedWhen4, listArt4, parentPath4 } from '@/engine/core/scan';
import { byId } from '@/engine/data/demo-library';
import { icon } from '@/engine/data/icons';
import { focusKey4 } from '@/engine/device/remote';
import { flowIndex, positionFlow, shiftFlow } from '@/engine/screens/flow';
import { cfg, isFavorite, scene, state, view } from '@/engine/state/store';
import { extendConfig, name4, norm4, register } from '@/engine/ui/extensions';
import { anim, cover, seeded, toast } from '@/engine/ui/kit';
import { navigate, remember } from '@/engine/ui/nav';
import { savePrefs } from '@/engine/core/save';

// Album identity is independent of sort position. The same card stays in view when sorting.

export const deck4=s=>s.id==='flow';
export function groupCover4(g,idx=0){
 const t=byId.get(g.tracks[0])||{seed:idx+2};
 monitorArt4(t);
 if(g.tab==='lists'&&listArt4.has(g.name))return cover({pic:listArt4.get(g.name)});
 if(g.extra4)return `<div class="sleeve endCard4">${icon(g.extra4==='fave'?'heartOn':g.extra4==='guest'?'phones':'vinyls',39)}<b>${esc(g.name)}</b></div>`;
 return cover(t)
}
export const albumKey4=t=>[t.album,t.albumArtist||t.artist].join('|');
export function sortedAlbums4(groups){
 const first=g=>byId.get(g.tracks[0]),artist=g=>cfg.nameRule?first(g).albumArtist||first(g).artist:first(g).artist;
 if(cfg.albumSort===1)groups.sort((a,b)=>byDisplay4(artist(a),artist(b))||byDisplay4(a.name,b.name));
 if(cfg.albumSort===2)groups.sort((a,b)=>addedWhen4(first(b))-addedWhen4(first(a)));
 if(cfg.albumSort===3){
  const count=new Map(groups.map(g=>[g,g.tracks.reduce((n,id)=>n+(cfg.stats[id]?.count||0),0)]));
  groups.sort((a,b)=>count.get(b)-count.get(a))
 }
 if(cfg.albumSort===4)groups.sort(dateOrder4);
 if(cfg.albumSort===5)groups.sort((a,b)=>groupScore(b)-groupScore(a));
 if(cfg.albumSort===6){
  const r=seeded(cfg.flowSeed4);for(let i=groups.length-1;i>0;i--){const j=Math.floor(r()*(i+1));[groups[i],groups[j]]=[groups[j],groups[i]]}
 }
 return groups
}
export function buildDeck4(source){
 const groups=[];
 for(const album of source){
  const seen=new Set(),copy=new Map();
  for(const id of album.tracks){
   const t=byId.get(id);if(!t)continue;
   const path=parentPath4(t.path).replace(/\/(?:disc|CD|disk)\s*\d+$/i,'');
   const key=norm4(t.artist)+'|'+norm4(name4(t));
   if(!copy.has(path))copy.set(path,[]);
   copy.get(path).push({id,key})
  }
  for(const [path,pairs] of copy){
   const tracks=[];
   for(const {id,key} of pairs){
    if(cfg.skipCopies&&seen.has(key))continue;
    seen.add(key);tracks.push(id)
   }
   if(tracks.length)groups.push({...album,tracks,identity4:album.key+'|'+path});
   if(cfg.dedup4)break;
   seen.clear()
  }
 }
 return groups
}
export function prepareDeck4(){
 const s=scene(),g=s.artist4;
 const source=sortedAlbums4(groupTracks('albums',listFor('albums')));
 if(s.rated4)return buildDeck4(source.filter(a=>groupScore(a)));
 if(s.asGuest4)return buildDeck4(s.asGuest4);
 if(!g)return buildDeck4(source);
 const mine=new Set(g.tracks),by=norm4(g.name);
 const guest=[],main=[];
 for(const a of source){
  const t=byId.get(a.tracks[0]);
  if(nameParts(t.albumArtist||t.artist,true).some(v=>norm4(v)===by)){main.push(a);continue}
  if(a.tracks.some(id=>mine.has(id)||nameParts(byId.get(id).artist,true).some(v=>norm4(v)===by)))guest.push(a)
 }
 const cards=buildDeck4(main);
 const extra=(name,tracks,extra4)=>({name,tracks,tab:'collection',key:g.key+'|'+extra4,extra4});
 if(guest.length)cards.push({...extra('参与的合辑',guest.flatMap(x=>x.tracks),'guest'),guest});
 if(main.length||guest.length)cards.push(extra('全部专辑',[...new Set([...main,...guest].flatMap(a=>a.tracks))],'all'));
 const hearts=g.tracks.filter(id=>isFavorite(id));if(hearts.length)cards.push(extra('我喜欢',hearts,'fave'));
 return cards
}
export function focusIndex4(sc){
 const focus=sc.focus,target=sc.focusKey4;delete sc.focus;delete sc.focusKey4;
 const idx=state.groupItems.findIndex(g=>target?(g.identity4||g.key)===target:focus?g.name===focus:!g.act&&g.tracks.includes(state.cur));
 if(idx>=0)return idx;
 if(view()==='flow'&&!sc.artist4&&!sc.rated4)return Math.max(0,state.groupItems.findIndex(g=>g.key===cfg.lastAlbum4));
 return 0
}
export function followTrack4(t){
 const s=scene();if(s.id!=='flow'||!state.groupItems.length||s.artist4||s.rated4)return;
 const g=state.groupItems[flowIndex(s.idx||0)];
 if(g?.tracks.includes(state.prior4)){
  const next=state.groupItems.findIndex(x=>x.tracks.includes(t.id));if(next>=0)s.idx=next
 }
}

export function openFlowItem4(){
 const s=scene(),g=state.groupItems[flowIndex(s.idx)];if(!g)return;
 if(g.act){
  tap(g.act);if(!deck4(scene())&&g.tracks.length<=500)scene().turned4=true;return
 }
 if(g.extra4==='guest'){
  navigate('flow',{asGuest4:g.guest,title4:g.name});return
 }
 if(!g.tracks.length)return toast('无法读取这些歌曲');
 navigate('group',{info:g,turned4:true})
}
export function deckStep4(n){
 const s=scene();if(!deck4(s)||!state.groupItems.length)return;
 if(s.artist4||s.asGuest4){
  const bound=constrain(s.idx+n,0,state.groupItems.length-1);
  if(s.idx===bound){
   const node=$('.page:last-child .flowCards',pages);
   anim(node,[{transform:'none'},{transform:'translateX('+(-Math.sign(n)*12)+'px)'},{transform:'none'}],260);positionFlow(pages.lastElementChild,0,true);return
  }
  n=bound-s.idx
 }
 shiftFlow(n)
}
export function flowLetter4(i,literal=false){
 const g=state.groupItems[flowIndex(i)];if(!g)return '';
 // Direct manipulation follows the visible title. Wheel jumps use the sort groups.
 if(literal)return (String(g.name||'').trim().match(/^./u)?.[0]||'#').toUpperCase();
 const t=byId.get(g.tracks[0]);
 if(cfg.albumSort===4&&cfg.fastFlow)return String(t?.year||'—');
 const name=cfg.albumSort===1&&t?(cfg.nameRule?t.albumArtist||t.artist:t.artist):g.name;
 return initial(name)
}
export function jumpLetter4(dir){
 const s=scene(),list=state.groupItems,ix=flowIndex(s.idx);
 const starts=list.map((_,i)=>i).filter(i=>!i||flowLetter4(i)!==flowLetter4(i-1));
 if(!starts.length)return;
 const target=dir>0?starts.find(i=>i>ix)??0:starts.findLast(i=>i<ix)??starts.at(-1);
 s.idx=target;positionFlow(pages.lastElementChild,0,true);flashLetter4(target)
}
export let letterTimer4;
export function flashLetter4(ix,literal=false,held=false){
 const n=$('.page:last-child .flipArea',pages);if(!n||state.overlay)return;
 let b=$('.flowLetter4',n);if(!b){b=document.createElement('div');b.className='flowLetter4';n.appendChild(b)}
 b.classList.toggle('quickInitial',literal);
 b.textContent=flowLetter4(ix,literal);
 clearTimeout(letterTimer4);
 if(!held)letterTimer4=setTimeout(()=>b.remove(),literal?380:700)
}
export function showBar4(n){
 const bar=$('[data-flowbar]',n);if(!bar)return;
 clearTimeout(bar.hide4);bar.classList.add('engaged4');
 bar.hide4=setTimeout(()=>bar.classList.remove('engaged4'),1200)
}
export function flowMotion4(old,n,a,b,reverse){
 const entering=!!$('.flowCards',n),out=!!$('.flowCards',old);
 if(!entering&&!out)return;
 const flip=(out&&n.matches('.groupPage,.shelfPage,.favoritesPage'))||(entering&&old.matches('.groupPage,.shelfPage,.favoritesPage'));
 if(flip){
  const d=out?1:-1;
  a.splice(0,a.length,{opacity:0,transform:'perspective(680px) rotateY('+(-d*90)+'deg) scale(.68)'},{opacity:.03,offset:.27,transform:'perspective(680px) rotateY('+(-d*82)+'deg) scale(.7)'},{opacity:1,transform:'none'});
  b.splice(0,b.length,{opacity:1,transform:'none'},{opacity:0,transform:'perspective(680px) rotateY('+(d*90)+'deg) scale(.67)',offset:.6},{opacity:0});
 }else if(entering&&old.classList.contains('nowPage')){
  a.splice(0,a.length,{opacity:.28,transform:'scale(1.26)'},{opacity:1,transform:'none'});
  b.splice(0,b.length,{opacity:1,transform:'none'},{opacity:0,transform:'scale(.72) translateY(-24px)'})
 }else if((entering&&!reverse||out&&reverse)&&entering!==out){
  const target=entering?old:n,clone=target.cloneNode(true);clone.inert=true;clone.classList.add('splitGhost4');
  clone.querySelectorAll('[id]').forEach(x=>x.removeAttribute('id'));clone.querySelectorAll('[data-act]').forEach(x=>x.removeAttribute('data-act'));
  pages.prepend(clone);clone.style.zIndex='3';target.style.zIndex='3';
  const frame=side=>[{clipPath:side<0?'inset(0 50% 0 0)':'inset(0 0 0 50%)',transform:'none',opacity:1},{clipPath:side<0?'inset(0 50% 0 0)':'inset(0 0 0 50%)',transform:'translateX('+side*51+'%)',opacity:.8}];
  const left=frame(-1),right=frame(1);if(reverse){left.reverse();right.reverse()}
  const base=[{opacity:.3,transform:'scale(.94)'},{opacity:1,transform:'none'}];
  const other=entering?a:b,split=entering?b:a;
  other.splice(0,other.length,...(entering?base:base.reverse()));split.splice(0,split.length,...right);
  const f=anim(clone,left,245);if(f)f.onfinish=()=>clone.remove();else clone.remove()
 }
}

export function closeTurned4(){
 if(scene().foldAfter4&&state.stack.length>1&&deck4(state.stack.at(-2))){remember();state.stack.pop()}
}

extendConfig({dedup4:true,artLog4:false,flowSeed4:21687,lastAlbum4:'',artProblems4:[],artOverrides4:{}});
on('leavingTrack',()=>{state.prior4=state.cur});
on('track',followTrack4);
on('leave',k=>{
 if(k==='flow'&&state.groupItems.length&&!scene().artist4&&!scene().rated4&&scene().idx!=null){
  cfg.lastAlbum4=state.groupItems[flowIndex(scene().idx)]?.key||'';savePrefs()
 }
});
register('ratedFlow4',()=>{
 if(!Object.values(cfg.entityRatings).some(Boolean))return toast('请先给专辑评分');
 navigate('flow',{rated4:true})
});
register('flowopen',openFlowItem4);
on('action',(k,a)=>{
 if(k==='flownext'||k==='flowprev'){deckStep4(k==='flownext'?1:-1);return true}
 if(k==='flowOrder'){
  if(+a===6)cfg.flowSeed4=Math.floor(Math.random()*0x7fffffff);
  if(view()==='flow'){const g=state.groupItems[flowIndex(scene().idx)];scene().focusKey4=g?.identity4||g?.key}
 }
 if(k==='select'&&scene().turned4&&state.filtered.includes(a)&&!state.locked){scene().foldAfter4=true}
});

