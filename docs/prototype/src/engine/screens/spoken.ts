/**
 * screens/spoken.ts
 * 由 legacy/index.html 拆分：原行 6261-6345
 */
import { assetUrl } from '@/assets';
import { showNow } from '@/engine/core/actions';
import { player } from '@/engine/core/audio-engine';
import { $, constrain, el, esc, mmss } from '@/engine/core/dom';
import { isSpoken } from '@/engine/core/music-model';
import { elapsed, newQueue, seek, setTrack, speedRate, toggle } from '@/engine/core/playback';
import { omitTrack4 } from '@/engine/core/remove-track';
import { invalidateLibrary4 } from '@/engine/core/scan';
import { byId, library } from '@/engine/data/demo-library';
import { icon } from '@/engine/data/icons';
import { wheel4 } from '@/engine/device/remote';
import { openLayer } from '@/engine/overlays/layer';
import { tray } from '@/engine/overlays/quick';
import { newPicker } from '@/engine/overlays/settings';
import { empty } from '@/engine/screens/library';
import { cfg, current, scene, state, view } from '@/engine/state/store';
import { hint4, popup4 } from '@/engine/ui/extensions';
import { cmd, cover, playBtn, toast } from '@/engine/ui/kit';
import { back, navigate } from '@/engine/ui/nav';
import { category } from '@/engine/ui/prefs';
import { paint, routes } from '@/engine/ui/render';
import { topbar } from '@/engine/ui/screen-chrome';
import { savePrefs } from '@/engine/core/save';

// The narrated examples are original, short, offline chapters. They never enter the music index.
export const spokenExamples=[
 ['audiobook','到渡口去','第 1 章 · 渡口','沿河的钟表店',42.136,5,assetUrl('spoken-1.m4a')],
 ['podcast','安静的十秒钟','01 · 城市里的声音','声音散步',41.006,2,assetUrl('spoken-2.m4a')]
].map(([spoken,title,artist,album,len,art,url],i)=>{
 const t={id:'story'+i,title,artist,album,spoken,len,art,format:'AAC',number:1,starts:0,rate:22050,channels:1,sample:true,url,path:'内置试听 / '+album,seed:i};
 byId.set(t.id,t);return t
});
export const spokenKind=t=>(t?.spoken||cfg.localModes[t?.id])?'audiobook':'';
export const spokenTracks=()=>[...library,...spokenExamples].filter(t=>isSpoken(t)&&!omitTrack4(t));
export function spokenBookShelf(k){
 const items=spokenTracks(k),first=items.find(t=>t.id===state.cur)||items.find(t=>cfg.longPositions[t.id])||items[0];
 const pos=first.id===state.cur?elapsed():cfg.longPositions[first.id]||0;
 return `${topbar('听书',cmd('addSpoken5','添加音频','plus',22))}
 <div class="scroll pList talkList" data-touch="scroll">
  <button data-act="listenTalk:${first.id}" class="speakHero">${cover(first)}<span><small>${first.sample?'内置样章':pos?'上次听到':'从头开始'}</small><b>${esc(first.album)}</b><span>${pos?'续听 '+mmss(pos):'播放 '+mmss(first.len)}${icon('play',14)}</span></span></button>
  ${category('本地音频',items.map(t=>`<button data-act="listenTalk:${t.id}" class="playChapter">${icon(state.cur===t.id&&state.playing?'eq':'player',21)}<div class="rowtext"><strong>${esc(t.title)}</strong><small>${esc(t.artist)}</small></div><small>${mmss(t.len)}</small></button>`).join(''))}
  ${hint4('有声书和本地播客共用章节、倍速和书签。导入时自动识别 M4B、Audiobooks 和 Podcasts 目录。')}
 </div>`
}
export function spokenNow(){
 const t=current(),marks=cfg.marks[t.id]||[],jump=30;
 return `${topbar('正在听书',cmd('chapterMenu','章节选项','more',23))}
 <div class="voiceNow">
   <button class="voiceArt" data-act="chapters4" aria-label="章节列表">${cover(t)}</button>
   <strong class="oneLine">${esc(t.title)}</strong><span class="oneLine">${esc(t.album)} · ${esc(t.artist)}</span>
   <div class="seek voiceSeek" data-touch="seek" tabindex="0" role="slider" aria-label="章节进度" aria-valuemin="0" aria-valuemax="${t.len}"><div class="lineTrack"><i data-fill></i></div><div class="stamp"><span data-time></span><span data-time="left"></span></div></div>
   <div class="spokenTransport">${cmd('chapters4','章节列表','queue',21)}<button data-act="skipSeconds:${-15}" aria-label="后退 15 秒">${icon('rewind',31)}<b>15</b></button>${playBtn('mainplay')}<button data-act="skipSeconds:${jump}" aria-label="前进 ${jump} 秒">${icon('rewind',31)}<b>${jump}</b></button>${cmd('saveMark','添加书签','bookmark',22)}</div>
   <div class="spokenTools"><button data-act="speed">${cfg.spokenSpeed}×</button><button data-act="marks">书签${marks.length?' '+marks.length:''}</button><button data-act="sleep">${icon('moon',17)}定时</button></div>
 </div>`
}
export function myMarks(){
 const t=byId.get(scene().track)||current(),items=cfg.marks[t.id]||[];
 return `${topbar('书签',cmd('saveMark','在当前位置添加书签','plus',21))}
 ${items.length?`<div class="scroll pList" data-touch="scroll"><p class="fine">${esc(t.title)}</p>${items.map((v,i)=>`<div class="markLine"><button data-act="goMark:${i}">${icon('bookmark',19)} ${mmss(v)}</button>${cmd('dropMark:'+i,'移除书签','minusCircle',21)}</div>`).join('')}</div>`:empty('bookmark','没有书签','记录当前进度，下次可直接跳到这里。','saveMark','添加书签')}`
}
export function spokenManage(){
 const files=library.filter(t=>!t.demo);
 return `${topbar('管理'+'听书')}${!files.length?empty('library','还没有本地音频','从自己的文件中导入音频。','talkFile:'+scene().mode,'选择文件'):`<div class="scroll pList" data-touch="scroll"><p class="fine">点选文件加入${'听书'}，再次点选会移回音乐。</p>${files.map(t=>`<button data-act="fileAs:${t.id}" class="checkItem" aria-pressed="${isSpoken(t)}"><span class="oneLine">${esc(t.title)}</span><i>${isSpoken(t)?icon('tick',17):''}</i></button>`).join('')}</div>`}`
}

export function voiceTray(name,arg){
 if(name==='chapterMenu')return tray(current().title,[
  ...(wheel4.embedded?[['saveMark','添加书签','bookmark'],['speed','播放速度 · '+speedRate()+'×','speed'],['sleep','睡眠定时','moon']]:[]),
  ['fromStart','从头播放','rewind'],['queue','播放队列','queue'],['info','文件信息','info']
 ]);
 return ''
}
export function skipSeconds(v){
 const pos=constrain(elapsed()+v,0,Math.max(0,current().len-.25));seek(pos);toast((v>0?'前进 ':'后退 ')+Math.abs(v)+' 秒',null,850)
}
export function voiceAction(k,arg){
 switch(k){
  case 'chapterMenu':openLayer(k);break;
  case 'addSpoken5':popup4('添加到听书',[['talkFile:audiobook','导入音频','import'],['talkLibrary:audiobook','从曲库选择','library']]);break;
  case 'listenTalk':{
   const t=byId.get(arg),tracks=spokenTracks(spokenKind(t)).filter(v=>!!v.sample===!!t.sample&&v.album===t.album);
   newQueue(tracks.map(v=>v.id),t.album,arg);
   if(arg!==state.cur)setTrack(arg,true);else if(!state.playing)toggle();showNow();break}
  case 'talkFile':el(arg+'File').click();break;
  case 'talkLibrary':navigate('spokenManage',{mode:arg});break;
  case 'fileAs':{
   const currentMode=cfg.localModes[arg];if(currentMode)delete cfg.localModes[arg];else cfg.localModes[arg]=scene().mode;
   if(arg===state.cur&&state.playing)player.playbackRate=speedRate();
   invalidateLibrary4();savePrefs();paint();break}
  case 'skipSeconds':skipSeconds(+arg);break;
  case 'fromStart':seek(0);if(!state.playing)toggle();break;
  case 'marks':navigate('marks',{track:state.cur});break;
  case 'saveMark':{
    const id=view()==='marks'?scene().track||state.cur:state.cur;if(state.cur!==id){toast('请返回当前章节再添加');break}
    const marks=cfg.marks[id]||(cfg.marks[id]=[]),pos=Math.floor(elapsed());if(marks.includes(pos)){toast('此处已有书签');break}
    marks.push(pos);marks.sort((a,b)=>a-b);savePrefs();paint();toast('已保存书签 '+mmss(pos));break}
  case 'goMark':{
   const id=scene().track||state.cur;if(id!==state.cur)setTrack(id,false);seek(cfg.marks[id][+arg]);if(!state.playing)toggle();back();break}
  case 'dropMark':{
    const id=scene().track||state.cur,marks=cfg.marks[id],pos=marks.splice(+arg,1)[0];savePrefs();paint();toast('已移除书签',()=>{marks.splice(+arg,0,pos);savePrefs();paint()});break}
  default:return false
 }
 return true
}

Object.assign(routes,{audiobook:()=>spokenBookShelf('audiobook'),spokenManage,marks:myMarks});
newPicker('audiobookFile','.mp3,.wav,.flac,.m4b,.m4a,.ogg,.opus,.aac,.cue,.jpg,.png');
el('audiobookFile').multiple=true;

