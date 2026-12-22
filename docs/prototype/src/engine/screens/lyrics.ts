/**
 * screens/lyrics.ts
 * 由 legacy/index.html 拆分：原行 3833-3865
 */
import { $, $$, esc, mmss, motion, pages } from '@/engine/core/dom';
import { gesture } from '@/engine/core/gestures';
import { lyricsRows4 } from '@/engine/core/lyrics-files';
import { elapsed } from '@/engine/core/playback';
import { icon } from '@/engine/data/icons';
import { empty } from '@/engine/screens/library';
import { full } from '@/engine/stage/index';
import { cfg, current, lyricNudge, state, whenever } from '@/engine/state/store';
import { cmd, playBtn } from '@/engine/ui/kit';
import { topbar } from '@/engine/ui/screen-chrome';

export function pageLyrics(){
  const t=current(),lines=lyricsRows4(t),full=cfg.fullLyrics&&lines.length;state.lines=lines;
  return `${full?'':topbar(t.title,cmd('lyricopts','歌词选项','more',22))}
  ${lines.length?`<div class="scroll lyricList ${lines[0]?.plain?'plain':''} ${cfg.fullLyrics?'big':''}" data-touch="lyrics">${lines.map((l,i)=>`<button class="lyric" data-act="${l.plain?'biglyrics':'line:'+i}" title="${l.plain?'':mmss(l.time)}">${esc(l.text)}</button>`).join('')}</div>
  <button class="returnLyrics" data-act="resync" hidden>${icon('undo',15)}回到当前</button>`:empty('lyrics','暂无同步歌词','可选择 LRC、纯文本，或搜索示例歌词。','lyricsFind4','查找歌词')}
  ${full?cmd('biglyrics','退出全屏歌词','shrink',19,'bigexit'):`<div class="lyricCtrl">${cmd('now','回到封面','disc',23)}${cmd('prev','上一首','prev',22)}${playBtn('lPlay')}${cmd('next','下一首','next',22)}${cmd('queue','播放队列','queue',22)}</div>`}`
}
export function lineAt(lines,v){
  let lo=0,hi=lines.length;
  while(lo<hi){const m=(lo+hi)>>1;if(lines[m].time<=v)lo=m+1;else hi=m}
  return lo-1;
}
export function followLyric(v,immediate=false){
  const box=$('.page:last-child .lyricList',pages);if(!box||!state.lines?.length||state.lines[0].plain)return;
  const idx=lineAt(state.lines,v+lyricNudge());
  if(idx!==state.lastLyric||immediate){
    state.lastLyric=idx;
    $$('.active',box).forEach(b=>b.classList.remove('active'));
    const b=box.children[idx];
    if(!b)return;
    b.classList.add('active');
    if(whenever()>state.lyricUntil&&gesture?.zone!=='lyrics')box.scrollTo({top:b.offsetTop+b.offsetHeight/2-box.clientHeight*.46,behavior:immediate||motion.matches?'instant':'smooth'})
  }
}
export function manualLyric(){
  if(state.lines?.[0]?.plain)return;
  state.lyricUntil=Infinity;
  const n=$('.returnLyrics',pages);if(n)n.hidden=false;
}
export function resyncLyric(){
  state.lyricUntil=0;state.lastLyric=-1;
  const n=$('.returnLyrics',pages);if(n)n.hidden=true;followLyric(elapsed())
}
