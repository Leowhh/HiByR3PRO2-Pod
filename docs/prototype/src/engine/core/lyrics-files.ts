/**
 * core/lyrics-files.ts
 * 由 legacy/index.html 拆分：原行 8349-8438
 */
import { tap } from '@/engine/core/actions';
import { albumKey4 } from '@/engine/core/album-deck';
import { activeArt4, artwork4, defaultArt7 } from '@/engine/core/artwork';
import { $, esc, mmss, on, pad, pages } from '@/engine/core/dom';
import { fileStem, fromText, readTextFile } from '@/engine/core/files';
import { albumTrack4 } from '@/engine/core/library-nav';
import { makeZip4 } from '@/engine/core/tone-banks';
import { saveBlob } from '@/engine/core/tone';
import { library } from '@/engine/data/demo-library';
import { icon } from '@/engine/data/icons';
import { timedText } from '@/engine/data/tone-presets';
import { row } from '@/engine/screens/library';
import { manualLyric } from '@/engine/screens/lyrics';
import { cfg, current, scene, state, view, whenever } from '@/engine/state/store';
import { addActions, bottom4, chip4, declare, featurePage, fileInput4, hero4, hint4, line4, name4, norm4, resetTop, section4, slug4 } from '@/engine/ui/extensions';
import { cover, toast } from '@/engine/ui/kit';
import { navigate } from '@/engine/ui/nav';
import { category } from '@/engine/ui/prefs';
import { routes } from '@/engine/ui/render';

// Both supplied LRC files and the bundled original listening sketches are local.
export const lyrics4={over:new Map(),history:new Map(),current:null};
export function lyricsRows4(t){
 if(lyrics4.over.has(t.id))return lyrics4.over.get(t.id);
 if(lyrics4.current?.track!==t||lyrics4.current?.lines!==t.lines)lyrics4.current={track:t,lines:t.lines,data:timedText(t)};
 return lyrics4.current.data
}
export function plainKey4(s){return norm4(s).normalize('NFD').replace(/\p{M}/gu,'')}
export function packetLrc4(lines){
 return lines.map(l=>{
  if(l.plain)return l.text;
  const t=Math.round(l.time*100);return '['+pad(Math.floor(t/6000))+':'+pad(Math.floor(t/100)%60)+'.'+pad(t%100)+']'+l.text
 }).join('\n')+'\n'
}
export function filenameLrc4(t){return slug4((t.cue?pad(t.number)+' '+t.title:fileStem(t.path?.split('/').pop()||t.title))||'Lyrics')+'.lrc'}
export function albumLrc4(t){
 return library.filter(x=>albumKey4(x)===albumKey4(t)&&!x.service).sort((x,y)=>albumTrack4(x.id,y.id))
}
export function lrcChoices4(){
 const t=activeArt4(),k=albumKey4(t),words=lyricsRows4(t).length;
 const hasArt=artwork4.pictures.has(k)||Number.isInteger(cfg.artOverrides4[k]);
 return featurePage('封面与歌词',
 section4(line4('chooseLocalPic4','更换专辑封面',defaultArt7(t)?'默认封面 · 落日回声':t.album,cover(t))+(hasArt?line4('restoreArt4','还原封面','',icon('rewind',19)):''))+
 section4(line4('lyricFile4','选择歌词文件',t.title+' · LRC 或 TXT',chip4('lyrics',5))+(lyrics4.over.has(t.id)?line4('restoreLrc4','还原歌词','',icon('rewind',18)):''))+
 hint4('自动匹配同名歌词与目录封面。缺图或图片损坏时显示默认封面。手动替换仅在本次打开期间有效。')+
 (words?category('导出歌词',line4('writeLrc4','这首歌',filenameLrc4(t),icon('save',19))+line4('writeLrc4:album','整张专辑','ZIP · 仅打包已有歌词',icon('down4',19))):''))
}

export function previewWords4(){
 const s=scene(),lines=s.test4;
 return featurePage('预览歌词',hero4(s.name4,lines.length+' 行 · '+(lines[0]?.plain?'纯文本':'同步歌词'))+
  `<div class="previewWords4">${lines.map(l=>`<p>${l.plain?'':`<small>${mmss(l.time)}</small>`}${esc(l.text)}</p>`).join('')}</div>`,'','',bottom4('commitWords4','用于当前歌曲','tick'))
}

export function setWords4(id,data){
 if(data)lyrics4.over.set(id,data);else lyrics4.over.delete(id);
 lyrics4.history.delete(id);state.lyricUntil=0;state.lastLyric=-1;
 if(view()==='previewWords4')state.stack.pop();
 if(view()==='lyricsFind4'&&id===state.cur&&state.stack.at(-2)?.id==='lyrics')state.stack.pop();
 resetTop();
 toast(data?'已替换本页歌词':'已还原歌词')
}

export function jumpHeldLine4(){
 if(!state.lines?.length||state.lines[0].plain)return false;
 const box=$('.page:last-child .lyricList',pages),mid=box.scrollTop+box.clientHeight*.46;
 const at=Array.from(box.children,(b,i)=>[i,Math.abs(b.offsetTop+b.offsetHeight/2-mid)]).sort((a,b)=>a[1]-b[1])[0][0];
 tap('line:'+at);return true
}

declare('lyricsFind4','封面与歌词',['now'],'播放','本地封面、歌词替换与导出。','lyrics',lrcChoices4);
routes.previewWords4=previewWords4;
fileInput4('lyricFile4','.lrc,.txt',false,async([file])=>{
 const id=activeArt4().id;const test4=fromText(await readTextFile(file));
 if(!test4.length)return toast('未找到有效歌词');
 navigate('previewWords4',{test4,name4:file.name,forTrack4:id})
});
addActions({
 media5:id=>navigate('lyricsFind4',{track:id||state.cur}),
 commitWords4:()=>setWords4(scene().forTrack4,scene().test4),
 restoreLrc4:()=>setWords4(activeArt4().id,null),
 writeLrc4:kind=>{
  const t=activeArt4();if(kind==='album'){
   const files=[];let i=0;for(const row of albumLrc4(t)){const v=lyricsRows4(row);if(v.length)files.push(['Lyrics/'+pad(++i)+' '+filenameLrc4(row),packetLrc4(v)])}
   if(!files.length)return toast('专辑暂无可用歌词');
   saveBlob(slug4(t.album||'Lyrics')+'.zip',makeZip4(files),'application/zip');toast('已打包 '+files.length+' 首歌词')
  }else{
   const v=lyricsRows4(t);if(!v.length)return toast('暂无歌词');
   saveBlob(filenameLrc4(t),packetLrc4(v))
  }
 }
});
on('action',k=>{
 if(view()==='lyrics'&&k==='holdPlay')return jumpHeldLine4();
 if(k==='resync'||k==='line')lyrics4.history.delete(state.cur)
});
on('leave',k=>{
 if(k!=='lyrics')return;
 const node=$('.page:last-child .lyricList',pages);
 if(node&&(state.lyricUntil>whenever()||state.lines?.[0]?.plain))lyrics4.history.set(state.cur,node.scrollTop)
});
on('render',n=>{
 if(view()!=='lyrics'||!lyrics4.history.has(state.cur))return;
 const node=$('.lyricList',n);if(node){node.scrollTop=lyrics4.history.get(state.cur);manualLyric();lyrics4.history.delete(state.cur)}
});
on('gesture',(g,x,y,h)=>{
 if(h&&x<0&&view()==='lyrics'&&g.x>23&&cfg.layout!==3){g.lyricPage4=true;return true}
});
on('gestureEnd',(g,ok,x,y,sx)=>{
 if(g.lyricPage4&&ok&&sx){navigate('visuals');return true}
});

