/**
 * screens/now.ts
 * 由 legacy/index.html 拆分：原行 4760-4841
 */
import { usableArt4 } from '@/engine/core/artwork';
import { $, $$, esc, pages } from '@/engine/core/dom';
import { measureEnvelope } from '@/engine/core/files';
import { down, gesture } from '@/engine/core/gestures';
import { toggle } from '@/engine/core/playback';
import { readLong4 } from '@/engine/core/tickers';
import { library } from '@/engine/data/demo-library';
import { heartButton } from '@/engine/overlays/queue';
import { playerShortcuts, segmentRange } from '@/engine/overlays/quick-actions';
import { keys } from '@/engine/stage/index';
import { cfg, current, state } from '@/engine/state/store';
import { cmd, cover, playBtn } from '@/engine/ui/kit';
import { back } from '@/engine/ui/nav';

export function transportRow(){
  return `<div class="controls">${cmd('library','音乐库','library',22,'subtle')}${cmd('prev','上一首','prev',27,'skip')}${playBtn('mainplay')}${cmd('next','下一首','next',27,'skip')}${cmd('queue','播放队列','queue',23,'subtle')}</div>`
}
export function fineSeek(){
  return `<div class="seek slim" role="slider" tabindex="0" aria-label="播放进度" aria-valuemin="0" aria-valuemax="${current().len}" data-touch="seek">
    <div class="lineTrack"><i data-fill></i>${segmentRange()}</div>
    <div class="stamp"><span data-time></span><span>${state.list.indexOf(state.cur)+1} / ${state.list.length}</span><span data-time="left"></span></div></div>`;
}
export function simpleTitle(){
  const t=current();
  return `<div class="metadata solo"><div class="names">
    <button class="song" data-act="album">${esc(t.title)}</button><button data-act="artist" class="singer">${esc(t.artist)}</button></div></div>`
}
export function precision(){return '<div class="precision"><span></span><b></b><small></small></div>'}
export function pageImmersive(){
  const t=current();
  const shown=usableArt4(t);
  const tone=['#203349','#353437','#083e64','#30211b','#44301c','#103324','#422e43','#39281e','#2f3c45' ][shown.art]||artTones.get(shown.pic)||'#213549';
  return `<div class="cinemaView" data-act="focus" style="--tone-bg:${tone}">
    <div class="cinemaNav">${cmd('back','返回','down',24)}${playerShortcuts()}${heartButton()}${cmd('trackmenu','歌曲选项','more',22)}</div>
    <div class="flatCover" data-touch="sleeves"><button data-act="focus" aria-label="显示或隐藏控制项">${cover(t)}</button>${precision()}</div>
    ${simpleTitle()}${fineSeek()}${transportRow()}
    </div>`
}
export function pageClassic(){
  const t=current();
  return `<div class="centerView fixedCenter4">
   <div class="nowTop">${cmd('back','返回','down',24)}
     <button class="nowSource" data-act="info">正在播放 · ${state.list.indexOf(state.cur)+1} / ${state.list.length}</button>${cmd('trackmenu','歌曲选项','more',22)}</div>
   <div class="flatCover" data-touch="sleeves"><button data-act="lyrics" aria-label="查看歌词">${cover(t)}</button>${precision()}</div>
   ${cmd('mode','播放模式',cfg.random?'shuffle':cfg.loop===2?'single':'repeat',21,'centerMode'+(cfg.loop||cfg.random?' hot':''))}
   ${heartButton()}${simpleTitle()}${fineSeek()}${transportRow()}</div>`
}
export let sleepControls;
export function toggleCinema(){
  const n=$('.page:last-child .cinemaView',pages);if(!n)return;
  n.classList.toggle('quiet');if(!n.classList.contains('quiet'))autoHide(n)
}
export function autoHide(n){
  clearTimeout(sleepControls);
  sleepControls=setTimeout(()=>{
    if(!n.isConnected)return;
    if(state.overlay||gesture||n.querySelector(':focus-visible')){autoHide(n);return}
    n.classList.add('quiet')
  },2200)
}
export function bindNow(n){
  if(!current().demo&&cfg.layout===0)measureEnvelope(current());
  const c=$('.cinemaView',n);if(c){autoHide(c);tintFromArt(c,usableArt4(current()).pic)}
  for(const b of $$('.song,.singer,.retroText4>.oneLine',n))readLong4(b,Infinity);
}


// Sample a local jacket just once. A reduced, dark colour keeps the white transport legible.
export const artTones=new Map();
export async function tintFromArt(sceneNode,url){
  if(!url||artTones.has(url))return;
  try{
    const img=new Image();img.src=url;await img.decode();
    const chip=document.createElement('canvas');chip.width=chip.height=16;
    const ctx=chip.getContext('2d');ctx.drawImage(img,0,0,16,16);
    const px=ctx.getImageData(0,0,16,16).data;
    const groups=Array.from({length:8},()=>[0,0,0,0]);
    for(let i=0;i<px.length;i+=4){
      if(px[i+3]<128)continue;
      const r=px[i],g=px[i+1],b=px[i+2],hi=Math.max(r,g,b),lo=Math.min(r,g,b);
      if(hi<24||lo>232)continue;
      const cluster=groups[(r>112?4:0)+(g>112?2:0)+(b>112?1:0)];
      const weight=.08+(hi-lo)/180;
      for(let k=0;k<3;k++)cluster[k]+=px[i+k]*weight;
      cluster[3]+=weight
    }
    const [r,g,b,w]=groups.sort((a,b)=>b[3]-a[3])[0];
    if(!w)return;
    const shade=[r,g,b].map(v=>Math.round(13+55*v/Math.max(r,g,b)));
    const tone='rgb('+shade.join(',')+')';
    if(artTones.size>=32)artTones.delete(artTones.keys().next().value);
    artTones.set(url,tone);
    if(sceneNode.isConnected&&usableArt4(current()).pic===url)sceneNode.style.setProperty('--tone-bg',tone)
  }catch{}
}

