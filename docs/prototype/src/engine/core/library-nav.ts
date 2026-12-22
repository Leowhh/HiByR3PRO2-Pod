/**
 * core/library-nav.ts
 * 由 legacy/index.html 拆分：原行 7960-8066
 */
import { tap } from '@/engine/core/actions';
import { on } from '@/engine/core/dom';
import { chooseScope, initial, keyFor, orderCmp, sortCN, tabs } from '@/engine/core/library';
import { groupTracks, visibleMusic } from '@/engine/core/music-model';
import { invalidateLibrary4, scan4 } from '@/engine/core/scan';
import { byId, library } from '@/engine/data/demo-library';
import { filterTracks, groupCell, row } from '@/engine/screens/library';
import { renderResults, storeQuery } from '@/engine/screens/search';
import { keys } from '@/engine/stage/index';
import { cfg, scene, state, view } from '@/engine/state/store';
import { addActions, declare, extendConfig, featurePage, hint4, line4, norm4, register, resetTop, section4, tabs4 } from '@/engine/ui/extensions';
import { cover, toast } from '@/engine/ui/kit';
import { navigate } from '@/engine/ui/nav';
import { category } from '@/engine/ui/prefs';
import { paint } from '@/engine/ui/render';

// Library navigation remains inside Music. A shortcut uses this same stack, including Back.

export const aIsArtist4=g=>['artists','albumArtists'].includes(g?.tab);
export function hasChinese4(){return true}
export function byDisplay4(a,b){
 if(!hasChinese4()){
  const category=s=>/^[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Hangul}]/u.test(s);
  const x=category(a),y=category(b);if(x!==y)return +x-(+y);if(x)return a===b?0:a>b?1:-1
 }
 return sortCN.compare(a,b)
}
export function albumTrack4(a,b){
 const t=byId.get(a),u=byId.get(b);
 return (t?.disc||1)-(u?.disc||1)||(t?.number||1)-(u?.number||1)||byDisplay4(t?.title||'',u?.title||'')
}
export function libraryRows4(tab){
 const key=[tab,cfg.showDemo,cfg.sort,cfg.nameRule,cfg.lang4,cfg.splitArt,scan4.version,library.length,Object.keys(cfg.localModes).length].join('/');
 const cache=state.cachedLib4||=new Map();
 if(cache.has(key))return cache.get(key);
 const items=visibleMusic().map(t=>{const value=keyFor(t,tab);return {t,value,i:initial(value)}});
 items.sort((a,b)=>orderCmp(a.i,b.i)||byDisplay4(a.value,b.value)||albumTrack4(a.t.id,b.t.id));
 if(cache.size>9)cache.clear();const rows=items.map(e=>e.t);cache.set(key,rows);return rows
}
export function canPlay4(){
 return true
}

export function resultTabs4(){
 const s=scene(),tab=s.tab4||0,key=[state.query,cfg.nameRule,cfg.splitArt,cfg.splitGenre,cfg.showDemo,scan4.version,library.length].join('|');
 if(s.results4?.key!==key){
  const tracks=filterTracks(state.query),source=visibleMusic(),q=norm4(state.query);
  s.results4={key,tracks,source,q,groups:{}}
 }
 const r=s.results4,by=['songs','artists','albums','genres'][tab];
 const head=tabs4('searchTab4',['歌曲','歌手','专辑','流派'],tab);
 chooseScope(r.tracks.map(t=>t.id));
 if(!tab)return head+(r.tracks.length?r.tracks.map(t=>row(t)).join(''):hint4('没有匹配的歌曲'));
 const matched=new Set(r.tracks.map(t=>t.id));
 state.groupItems=r.groups[by]||=groupTracks(by,r.source).filter(g=>norm4(g.name).includes(r.q)||g.tracks.some(id=>matched.has(id)));
 return head+(state.groupItems.length?state.groupItems.map((g,i)=>groupCell(g,i,false)).join(''):hint4('此分类没有匹配结果。'))
}

export function byEra4(years){
 const groups=groupTracks(years?'years':'decades',visibleMusic()).filter(g=>g.name!=='未标注');
 return groups.sort((a,b)=>(years?-1:1)*(parseInt(a.name)-parseInt(b.name)))
}

export function albumChild4(g){
 const songs=g.tracks.map(id=>byId.get(id)).filter(Boolean);
 return groupTracks('albums',songs).sort(dateOrder4)
}
export function dateOrder4(a,b){
 const t=byId.get(a.tracks[0]),u=byId.get(b.tracks[0]),x=t.date4||String(t.year||''),y=u.date4||String(u.year||'');
 return (!x)-(!y)||(x===y?byDisplay4(a.name,b.name):(x<y?-1:1)*(cfg.yearOrder?1:-1))
}
export function detailChildren4(g){
 const can=aIsArtist4(g),era=['years','decades'].includes(g.tab);
 if(!can&&!era)return '';
 const albums=albumChild4(g);if(!albums.length)return '';
 const showSongs=!era&&(scene().songs4??!!cfg.withinArtist4),useGrid=cfg.artists4===1&&!era;
 state.groupItems=albums;
 const tabs=era?'':tabs4('artistPane4',['专辑','歌曲'],showSongs?1:0);
 if(showSongs)return tabs;
 return tabs+`<div class="${useGrid?'childGrid4':''}">${albums.map((a,i)=>groupCell(a,i,useGrid)).join('')}</div>`
}
export function detailRows4(g,ids){
 const front=detailChildren4(g);
 if(front&&(!aIsArtist4(g)||!(scene().songs4??!!cfg.withinArtist4)))return front;
 const isAlbum=g.tab==='albums',multi=isAlbum&&new Set(ids.map(id=>byId.get(id).disc||1)).size>1;
 return front+ids.map((id,i)=>{
  const t=byId.get(id),disc=t.disc||1,header=multi&&(i===0||disc!==(byId.get(ids[i-1]).disc||1));
  return (header?`<h4 class="discTitle4">Disc ${disc}</h4>`:'')+row(t,{album:isAlbum,number:multi?(t.number||1)-1:i})
 }).join('')
}

export function listIndices4(){return cfg.lists.map((p,i)=>[p,i]).sort(([a],[b])=>byDisplay4(a.name,b.name))}

extendConfig({artists4:0,withinArtist4:0});
cfg.artists4=0;
on('action',(k,a)=>{
 if(['mixall','all','flowPlay'].includes(k)&&!canPlay4())return true;
 if(k==='rnd'&&a!=='off'&&!canPlay4())return true;
 if(k==='group'){
  const g=state.groupItems[+a];if(!g?.tracks.length){toast('分类当前不可用');return true}
  if(view()==='search')storeQuery();
  if(aIsArtist4(g)&&cfg.artists4===2){navigate('flow',{artist4:g});return true}
 }
 if(k==='artist'&&cfg.artists4===2){
  const id=a||state.cur,t=byId.get(id),g=groupTracks('artists',visibleMusic()).find(g=>g.tracks.includes(id));
  if(t&&g){navigate('flow',{artist4:g});return true}
 }
});
register('searchTab4',n=>{scene().tab4=+n;renderResults()});
on('option',k=>{if(['lang4','sort','showDemo','nameRule','splitArt','splitGenre'].includes(k))invalidateLibrary4()});
declare('era4','年代与年份',['music'],'音乐与歌单','按发行年份或年代浏览完整专辑，机身切歌键切换标签。','day',()=>{
 const s=scene(),ix=s.era4||0,groups=s.groups4=byEra4(ix);
 return featurePage('年代与年份',tabs4('eraTab4',['年代','发行年份'],ix)+section4(groups.map((g,i)=>{
  const albums=new Set(g.tracks.map(id=>byId.get(id).album));
  return line4('yearPage4:'+i,g.name,albums.size+' 张专辑 · '+g.tracks.length+' 首',cover(byId.get(g.tracks[0])))
 }).join('')||hint4('没有标注发行年份的曲目。')))
});
addActions({
 eraTab4:i=>{scene().era4=+i;resetTop()},
 yearPage4:i=>{const g=scene().groups4[i];if(!g?.tracks.length)return toast('年代暂不可用');navigate('group',{info:g})},
 artistPane4:i=>{scene().songs4=!!+i;paint()}
});
on('key',k=>{
 if(view()==='era4'&&!state.overlay&&!state.off&&!state.locked&&['next','prev'].includes(k)){tap('eraTab4:'+(!scene().era4?1:0));return true}
});

