/**
 * screens/chapters.ts
 * 由 legacy/index.html 拆分：原行 7062-7084
 */
import { mmss } from '@/engine/core/dom';
import { isSpoken } from '@/engine/core/music-model';
import { elapsed, newQueue, seek, setTrack, toggle } from '@/engine/core/playback';
import { byId } from '@/engine/data/demo-library';
import { icon } from '@/engine/data/icons';
import { spokenExamples } from '@/engine/screens/spoken';
import { current, scene, state } from '@/engine/state/store';
import { declare, featurePage, line4, register, rejoin4 } from '@/engine/ui/extensions';
import { listenBars } from '@/engine/ui/kit';
import { navigate, openDirect } from '@/engine/ui/nav';
import { category } from '@/engine/ui/prefs';

export function chapterRows4(t){
 if(t.chapters?.length)return t.chapters.map((m,i)=>({...m,id:t.id,index:i}));
 const related=[...byId.values()].filter(a=>a.cue&&a.url===t.url||isSpoken(a)&&a.album===t.album&&a.artist===t.artist&&a.spoken===t.spoken&&a.service===t.service);
 return (related.length?related:[t]).map((v,i)=>({id:v.id,time:0,title:v.title,index:i}))
}
export function chaptersPage4(){
 const t=current(),rows=chapterRows4(t),s=scene();
 s.chapters=rows;
 const active=rows.findLastIndex(x=>x.id===state.cur&&x.time<=elapsed());
 return featurePage('章节',category(t.album,rows.map((m,i)=>line4('toChapter4:'+i,m.title,t.chapters?.length?mmss(m.time):mmss(byId.get(m.id).len),'',i===active?listenBars():icon('play',16))).join('')))
}
export function openChapter4(i){
 const item=scene().chapters[i];if(item.id!==state.cur)setTrack(item.id,true);
 seek(item.time);if(!state.playing)toggle();rejoin4('now')
}

register('toChapter4',openChapter4);
declare('chapters4','章节导航',['audiobook','now'],'收听与资料','有声书与播客查找章节，支持 ID3 CHAP、MP4 标记与 CUE 分轨。','books',chaptersPage4,()=>{
 const id=spokenExamples[0].id;
 if(!isSpoken(current())){newQueue([id],'听书样章');setTrack(id,false)}
 openDirect('audiobook');navigate('now');navigate('chapters4')
});

