/**
 * core/music-model.ts
 * 由 legacy/index.html 拆分：原行 5728-5793
 */
import { $, esc, mmss } from '@/engine/core/dom';
import { albumTrack4, byDisplay4, hasChinese4 } from '@/engine/core/library-nav';
import { initial, orderCmp, sortCN } from '@/engine/core/library';
import { inLibrary4 } from '@/engine/core/scan';
import { byId, library } from '@/engine/data/demo-library';
import { field } from '@/engine/data/options';
import { empty, groupCell } from '@/engine/screens/library';
import { keys } from '@/engine/stage/index';
import { cfg, scene, state } from '@/engine/state/store';
import { entries } from '@/engine/ui/guide';
import { cmd, cover, toast } from '@/engine/ui/kit';
import { navigate } from '@/engine/ui/nav';
import { category, prefRow } from '@/engine/ui/prefs';
import { routes } from '@/engine/ui/render';
import { mini, topbar } from '@/engine/ui/screen-chrome';

// One music app, with multiple entry points. Deep links share the same model and page history.
export const browserNames={albums:'专辑',artists:'歌手',folders:'文件夹',genres:'流派',years:'发行年份',decades:'年代',formats:'音频格式',composers:'作曲家',albumArtists:'专辑歌手',hires:'高解析度',ratings:'评分',songs:'歌曲'};
export function visibleMusic(){return library.filter(t=>inLibrary4(t))}
export function isSpoken(t){return !!(t?.spoken||cfg.localModes[t?.id])}
export function isHires(t){return (t.bits>=24&&t.rate>=88200)||/^DS[DF]$/.test(t.format)}
export function nameParts(s,split){
 return [...new Set((split?String(s||'').split(/\s*[;；]\s*|\s+\/\s+|\s+feat\.?\s+/i):[s]).map(t=>(t||'').trim()).filter(Boolean))]
}
export function tagNames(t,tab){
 const artist=cfg.nameRule?(t.albumArtist||t.artist):t.artist;
 const name=({albums:t.album,artists:artist,folders:t.folder,genres:t.genre,years:t.year,decades:t.year&&Math.floor(+t.year/10)*10+' 年代',composers:t.composer,albumArtists:t.albumArtist||t.artist,formats:t.format})[tab];
 const names=nameParts(name&&String(name),tab==='genres'?cfg.splitGenre:['artists','albumArtists','composers'].includes(tab)&&cfg.splitArt);
 return names.length?names:['未标注']
}
export function groupKey(group){return group.key||group.tab+'|'+group.name}
export function groupScore(group){return cfg.entityRatings[groupKey(group)]||0}
export function groupTracks(tab,entries){
 const map=new Map();
 for(const t of entries){
  for(const name of tagNames(t,tab)){
   const albumId=tab==='albums'?'|'+(t.albumArtist||t.artist):'';
   const pathId=tab==='folders'?'|'+t.path.split('/').slice(0,-1).join('/'):'';
   const key=tab+'|'+name+albumId+pathId;
   if(!map.has(key))map.set(key,{key,name,tab,tracks:[],letter:initial(!hasChinese4()?name:tab==='albums'?t.ap||name:tab==='artists'&&name===t.artist?t.py||name:name)});
   map.get(key).tracks.push(t.id)
  }
 }
 const groups=[...map.values()];
 if(tab==='albums')for(const g of groups)g.tracks.sort(albumTrack4);
 if(tab==='folders')for(const g of groups)g.tracks.sort((a,b)=>byDisplay4(byId.get(a).path,byId.get(b).path));
 if(tab==='years'||tab==='decades')groups.sort((a,b)=>a.name==='未标注'?1:b.name==='未标注'?-1:(cfg.yearOrder?1:-1)*sortCN.compare(a.name,b.name));
 else if(tab!=='albums'||!cfg.albumSort)groups.sort((a,b)=>orderCmp(a.letter,b.letter)||byDisplay4(a.name,b.name));
 return groups
}
export function subLibrary(){
 const sc=scene(),by=sc.by;
 const items=groupTracks(by,visibleMusic());
 state.groupItems=sc.rating?items.filter(g=>groupScore(g)).sort((a,b)=>groupScore(b)-groupScore(a)):items;
 return `${topbar(sc.rating?'已评'+browserNames[by]:browserNames[by],sc.rating&&by==='albums'?cmd('ratedFlow4','用唱片架查看','vinyls',22):cmd('search','搜索','search',21))}
 ${state.groupItems.length?`<div class="scroll detailList" data-touch="scroll">${state.groupItems.map((g,i)=>groupCell(g,i,false)).join('')}</div>`:empty(sc.rating?'star':'library',sc.rating?'还没有评分':'没有可用曲目',sc.rating?'长按专辑或歌手，为它评分。':'导入有标签的音乐文件后重试。',sc.rating?by:'import',sc.rating?'去评分':'导入音乐')}${mini()}`
}
export function goSubset(key,name,filter){
 const tracks=visibleMusic().filter(filter).map(t=>t.id);if(!tracks.length){toast('当前分类还没有歌曲');return}
 navigate('group',{info:{tab:key,name,tracks}})
}
export function scorePage(){
 const tracks=visibleMusic();
 return `${topbar('我的评分')}<div class="scroll pList" data-touch="scroll">
 ${category('歌曲',prefRow(field('smart:rated','全部已评分','star',3,tracks.filter(t=>cfg.ratings[t.id]).length+' 首'))+[5,4,3,2,1].map(i=>{
   const n=tracks.filter(t=>cfg.ratings[t.id]===i).length;
   return n?prefRow(field('ratedWith:'+i,i+' 星','starFill',3,n+' 首')):''
 }).join(''),'歌曲菜单可评分，点同一颗星取消。')}
 ${category('专辑与歌手',prefRow(field('ranked:albums','已评专辑','disc',4))+prefRow(field('ranked:artists','已评歌手','artist',0)),'评分与「我喜欢」独立保存。')}</div>`
}
export function statsPage(){
 const recent=Array.from({length:7},(_,i)=>{const date=new Date();date.setDate(date.getDate()-6+i);return [date.getDate(),cfg.listenDays[date.toDateString()]||0]});
 const peak=Math.max(1,...recent.map(a=>a[1]));
 const best=Object.keys(cfg.listenBySong).filter(k=>byId.has(k)).sort((a,b)=>cfg.listenBySong[b]-cfg.listenBySong[a]).slice(0,10);
 const total=recent.reduce((v,item)=>v+item[1],0);
 return `${topbar('听歌统计',cmd('manage','管理数据','more',20))}<div class="scroll pList statsList" data-touch="scroll">
  <h3>最近 7 天</h3><b>${Math.floor(total/60)} <small>分</small> ${Math.floor(total%60)} <small>秒</small></b>
  <div class="weekly">${recent.map(([day,val],i)=>`<button data-act="daySum:${i}" aria-label="${day} 日，${mmss(val)}"><i style="height:${Math.max(3,82*val/peak)}px"></i><span>${i===6?'今天':day}</span></button>`).join('')}</div>
  ${category('我的记录',prefRow(field('smart:recent','最近播放','clock',0))+prefRow(field('smart:frequent','最常播放','frequent',1))+prefRow(field('ratings','我的评分','star',3)))}
  ${best.length?`<h3>累计收听时长</h3>${best.map(id=>`<button data-act="detailTrack:${id}" class="listenRow">${cover(byId.get(id))}<span class="oneLine">${esc(byId.get(id).title)}</span><small>${mmss(cfg.listenBySong[id])}</small></button>`).join('')}`:'<p class="fine">播放后会在这里记录聆听时长。</p>'}</div>`
}

Object.assign(routes,{subLibrary,ratings:scorePage,statsPage});

