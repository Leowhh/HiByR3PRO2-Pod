/**
 * screens/library.ts
 * 由 legacy/index.html 拆分：原行 3707-3806
 */
import { $, esc, mmss, pad, pages } from '@/engine/core/dom';
import { detailRows4, resultTabs4 } from '@/engine/core/library-nav';
import { chooseScope, initial, keyFor, listFor, pyHead, pyText, tabs } from '@/engine/core/library';
import { browserNames, groupScore, groupTracks, isSpoken, visibleMusic } from '@/engine/core/music-model';
import { modes } from '@/engine/core/playback';
import { totalTime } from '@/engine/core/prefs-model';
import { queueWindow4 } from '@/engine/core/queue-model';
import { omitTrack4 } from '@/engine/core/remove-track';
import { excluded4, folderList5 } from '@/engine/core/scan';
import { phoneKey, searchHelp4 } from '@/engine/core/typing';
import { byId, library } from '@/engine/data/demo-library';
import { icon } from '@/engine/data/icons';
import { syllableHit } from '@/engine/data/syllables';
import { wheel4 } from '@/engine/device/remote';
import { playlistList5 } from '@/engine/overlays/queue';
import { albumsInOrder } from '@/engine/screens/flow';
import { keys } from '@/engine/stage/index';
import { cfg, current, scene, state, view } from '@/engine/state/store';
import { button4, hint4, name4 } from '@/engine/ui/extensions';
import { cmd, cover, listenBars } from '@/engine/ui/kit';
import { back } from '@/engine/ui/nav';
import { paint, saveScroll } from '@/engine/ui/render';
import { mini, topbar } from '@/engine/ui/screen-chrome';

export function row(t,o={}){
  const active=t.id===state.cur,mode=o.queue?'inqueue':'select';
  const sub=o.stat==='rated'?cfg.ratings[t.id]+' 星 · '+t.artist:o.stat==='frequent'?cfg.stats[t.id].count+' 次 · '+t.artist:o.album?mmss(t.len):o.length4?mmss(t.len)+' · '+t.artist:t.artist;
  const thumb=o.album?`<span class="number">${active?listenBars():pad(o.number+1)}</span>`:cover(t);
  return `<div class="track ${active?'current':''} ${o.album?'albumrow':''}" data-song="${t.id}" ${o.letter?'data-initial="'+o.letter+'"':''}>
    <div class="reveal">${icon('addnext',17)}下一首</div>
    <div class="rowfront"><button class="songRow" data-act="${mode}:${t.id}">${thumb}
    <span class="rowtext"><strong>${o.queue&&active?'<i class="here4">'+icon('play',12)+'</i>':''}${esc(o.queue?name4(t):t.title)}</strong>${o.album?'':'<small>'+esc(sub)+'</small>'}</span>
    ${o.album?`<span class="duration">${sub}</span>`:active?listenBars():''}
    </button>${o.index?'':o.queue&&state.orderEdit?`<button data-touch="reorder" data-act="bump:${t.id}" class="reorderBtn" aria-label="拖动排序">${icon('handle',22)}</button>`:cmd('songmenu:'+t.id,'歌曲选项','more',19,'rowOpt')}</div></div>`
}
export function groupCell(g,idx,grid){
  const t=byId.get(g.tracks[0]),count=g.tracks.length,meta=g.tab==='albums'?(t.albumArtist||t.artist):count+' 首',rating=groupScore(g)?' · ★ '+groupScore(g):'';
  if(grid)return `<button class="albumTile" data-act="group:${idx}">${cover(t)}<span class="rowtext"><strong>${esc(g.name)}</strong><small>${esc(meta+rating)}</small></span></button>`;
  return `<button class="groupRow ${g.tab}" data-act="group:${idx}" data-initial="${g.letter}">${g.tab==='folders'?'<i class="folderMark">'+icon('folder',25)+'</i>':cover(t)}
    <span class="rowtext"><strong>${esc(g.name)}</strong><small>${esc(meta+rating)}</small></span>${icon('right',16)}</button>`
}
export function rail(letters){
  const uniq=[...new Set(letters)];if(uniq.length<5)return '';
  return `<div class="rail" data-touch="rail" aria-label="拖动字母索引" role="slider" tabindex="0" aria-valuemin="1" aria-valuemax="${uniq.length}" aria-valuenow="1">${uniq.map(c=>'<span>'+esc(c)+'</span>').join('')}</div>`
}
export function switchTab5(tab){
 const s=scene();
 if(!Object.hasOwn(tabs,tab)||view()!=='library')return;
 if(wheel4.embedded)s.wheelTab5=true;
 const last=s.tab||'songs';
 if(last!==tab){
  saveScroll();(s.tabY5||={})[last]=s.y||0;s.y=s.tabY5[tab]||0;
  s.tab=state.lastTab=tab;paint('fade',true)
 }else if(wheel4.embedded)paint('',true);
 else $('.page:last-child .scroll',pages)?.scrollTo({top:0,behavior:'smooth'})
}
export function playBar5(n){
 return `<div class="playAll playBar5"><button data-act="all">${icon('play',15)}播放全部 <span>${n}</span></button><button data-act="mixall">${icon('shuffle',17)}随机</button></div>`
}
export function pageLibrary(){
 const tab=scene().tab||'songs',songs=tab==='songs',albums=tab==='albums',grid=albums&&state.albumMode==='grid';
 const context=albums?cmd('flow','唱片架','vinyls',22)+cmd('grid','切换列表和网格',grid?'listView':'tiles',20):
  tab==='collections'?cmd('listOptions5','歌单选项','more',21):tab==='folders'?cmd('scan4','更新音乐库','rotate',20):cmd('browse5','分类与排序','sort',20);
 const actions=`<div class="libhead">${cmd('back','返回','back',23)}<h2>音乐</h2>
 ${cmd('favorites','我喜欢','heart',21)}${context}${cmd('search','搜索','search',21)}</div>`;
 const nav=`<div class="tabs">${Object.keys(tabs).map(k=>`<button data-act="tab:${k}" class="${k===tab?'active':''}" aria-pressed="${k===tab}">${tabs[k]}</button>`).join('')}</div>`;
 let contents='',index='';state.groupItems=[];chooseScope([]);
 if(tab==='folders')contents=folderList5();
 else if(tab==='collections')contents=playlistList5();
 else{
  const rows=listFor(tab);
  if(songs)chooseScope(rows.map(t=>t.id));
  else state.groupItems=albums?albumsInOrder():groupTracks(tab,rows);
  if(!grid)index=rail(songs?rows.map(t=>initial(keyFor(t,tab))):state.groupItems.map(g=>g.letter));
  contents=songs&&rows.length?playBar5(rows.length)+rows.map(t=>row(t,{index:!!index,letter:initial(keyFor(t,tab))})).join(''):state.groupItems.map((g,i)=>groupCell(g,i,grid)).join('')
 }
 return `${actions}${nav}<div class="scroll libraryList ${index?'indexed':''} ${grid&&contents?'albumGrid':''}" data-touch="scroll">${contents||hint4('暂无音乐')+button4('import','导入音乐','import')}</div>${index}${mini()}`
}
export function pageGroup(){
  const g=scene().info;
  const ids=chooseScope(g.tracks),t=byId.get(ids[0]),sub=g.tab==='albums'?t.artist+' · ':'';
  return `<div class="libhead">${cmd('back','返回','back',23)}<h2>${esc(browserNames[g.tab]||tabs[g.tab]||'歌曲')}</h2>${cmd('search','搜索','search',21)}${cmd('groupTools','更多操作','more',22)}</div>
    <div class="scroll detailList" data-touch="scroll"><div class="albumHeader">${cover(t)}
      <div><h3>${esc(g.name)}</h3><div>${esc(sub)}${ids.length} 首${scene().turned4&&!cfg.flowLength?'':' · '+totalTime(ids)}${groupScore(g)?' · ★ '+groupScore(g):''}</div></div>
    </div>
    <div class="duo"><button data-act="all">${icon('play',15)}播放全部</button><button data-act="mixall">${icon('shuffle',17)}随机播放</button></div>
    ${detailRows4(g,ids)}</div>${mini()}`
}
export function empty(ico,title,body,act,txt){
  return `<div class="empty">${icon(ico,34,1.6)}<strong>${esc(title)}</strong><p>${esc(body)}</p>${act?'<button data-act="'+act+'">'+txt+'</button>':''}</div>`
}
export function pageFavorites(){
  const fav=chooseScope(cfg.favorites.filter(id=>byId.has(id)&&!excluded4(byId.get(id))));
  return `${topbar('我喜欢',fav.length?cmd('mixall','随机播放','shuffle',20):'')}
    ${fav.length?`<div class="scroll detailList" data-touch="scroll">${fav.map(id=>row(byId.get(id))).join('')}</div>`:empty('heart','还没有喜欢的歌曲','在播放页轻点爱心，歌曲就会出现在这里。','library','前往音乐库')}${mini()}`
}
export function pageLocal(){
  const ids=chooseScope(library.filter(t=>!t.demo&&!omitTrack4(t)).map(t=>t.id));
  return `${topbar('本次导入',cmd('import','导入音乐','import',21))}
    ${ids.length?`<div class="scroll detailList" data-touch="scroll">${ids.map(id=>row(byId.get(id))).join('')}</div>`:empty('import','导入本地音乐','支持 MP3、FLAC、WAV 及同名歌词。文件仅在当前网页播放。','import','选择文件')}${mini()}`
}
export function pageQueue(){
  const len=state.list.length;
  return `${topbar(state.orderEdit?'调整顺序':'播放队列',state.orderEdit?cmd('orderDone','完成','tick',22):cmd('sortQueue','队列选项','more',22))}
    <div class="queueMeta"><button data-act="backSource" class="oneLine">${state.orderEdit?'拖动右侧手柄':esc(state.source)+' · '+(state.list.indexOf(state.cur)+1)+' / '+len}</button>
    ${isSpoken(current())?'':cmd('mode',cfg.random?'随机播放':modes[cfg.loop],cfg.random?'shuffle':['queue','repeat','single'][cfg.loop],21,'hot')}</div>
    <div class="scroll queueList" data-touch="scroll">${queueWindow4().map(id=>row(byId.get(id),{queue:true})).join('')}</div>${mini()}`;
}
export function filterTracks(raw){
  const kw=raw.trim().toLowerCase(),q=pyText(raw);
  if(!kw)return [];
  const phone=/^[0-9]{1,24}$/.test(q);
  return visibleMusic().filter(t=>syllableHit(t,q,phone)||phone&&[t.py,t.ap,t.tp,t.album,t.artist,t.title].some(s=>s&&[pyText(s),pyHead(s)].some(x=>phoneKey(x).startsWith(q)))||[t.title,t.album,t.artist,t.genre||'',t.albumArtist||''].some(n=>n.toLowerCase().includes(kw))||
    (q&&[t.tp,t.ap,t.py].some(s=>s&&pyText(s).includes(q)))||
    (q&&[t.py,t.ap].some(s=>s&&pyHead(s).startsWith(q))));
}
export function searchRows(){
  if(!state.query.trim()){
    chooseScope([]);
    const history=cfg.history.map((s,i)=>`<div class="history"><button data-act="history:${i}">${icon('clock',16)}<span class="oneLine">${esc(s)}</span></button>${cmd('removeHistory:'+i,'移除该搜索','close',16)}</div>`).join('');
    return history?`<div class="histTitle">最近搜索 <button data-act="clearHistory">清空</button></div>${history}`:`<div class="queryHelp">${searchHelp4()}</div>`;
  }
  return resultTabs4();
}
