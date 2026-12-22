/**
 * ui/screen-chrome.ts
 * 由 legacy/index.html 拆分：原行 3618-3678
 */
import { $, esc, fmtHz, on } from '@/engine/core/dom';
import { down } from '@/engine/core/gestures';
import { stepId } from '@/engine/core/playback';
import { byId, library } from '@/engine/data/demo-library';
import { icon } from '@/engine/data/icons';
import { heartButton } from '@/engine/overlays/queue';
import { playerShortcuts } from '@/engine/overlays/quick-actions';
import { cfg, current, state } from '@/engine/state/store';
import { cmd, cover, playBtn, seeded } from '@/engine/ui/kit';
import { back } from '@/engine/ui/nav';
import { segmentRange } from '@/engine/overlays/quick-actions';

export function topbar(title,right='',action='back',cls=''){
  return `<div class="bar ${cls}">${cmd(action,'返回','back',23)}<h2>${esc(title)}</h2>${right||'<span></span>'}</div>`
}
export function mini(){
  const t=current();
  return `<div class="mini" data-touch="mini">
    <span class="miniLine"><i data-fill></i></span>
    <button data-act="now" class="trackGo" aria-label="打开播放页">${cover(t)}
      <span><strong>${esc(t.title)}</strong><small>${esc(t.artist)}</small></span>
    </button>${playBtn('smallplay')}${cmd('next','下一首','next',21,'mininext')}</div>`
}
export function waveform(t){
  if(!t.demo&&!t.wave)return '<svg width="280" height="31" viewBox="0 0 280 31" fill="currentColor" aria-hidden="true"><rect x="0" y="13" width="280" rx="2" height="4"/></svg>';
  let bars='';
  const rng=seeded(231+t.seed*3),spans=80;
  const b=t.wave||Array.from({length:spans},(_,i)=>{
    const shape=.24+.34*Math.abs(Math.sin(i*.147+.53))+.14*Math.cos(i*.49)+.22*Math.sin(i*.038+1.4);
    return Math.min(1,(.17+shape)*(.24+.85*rng())*(i>74||i<3?.54:1))});
  for(let i=0;i<spans;i++){
    const h=Math.max(3,Math.round(27*b[i]));bars+=`<rect x="${(i*3.5).toFixed(1)}" y="${(31-h)/2}" width="2.2" rx="1.1" height="${h}"/>`;
  }
  return `<svg width="280" height="31" viewBox="0 0 280 31" fill="currentColor" aria-hidden="true">${bars}</svg>`;
}
export function pageNow(){
  const t=current(),wave=waveform(t);
  const slides=[byId.get(stepId(-1)),t,byId.get(stepId(1))];
  const overlayLabels=[['mode',cfg.random?'随机':cfg.loop===2?'单曲':cfg.loop?'循环':'顺序',cfg.random?'shuffle':['queue','repeat','single'][cfg.loop],cfg.random||cfg.loop],['lyrics','歌词','lyrics'],['sound','音效','sliders']];
  return `<div class="nowTop">
    ${cmd('back','收起播放页','down',24,'collapse')}
    ${playerShortcuts(`<button class="nowSource" data-act="info">${esc(t.format)}<i></i>${fmtHz(t.rate)}${t.format==='MP3'||!t.bits?'':'<i></i>'+t.bits+' bit'}</button>`)}
    ${cmd('trackmenu','歌曲选项','more',21,'more')}
  </div>
  <div class="carousel" data-touch="sleeves">
    <div class="strip">
      ${slides.map((s,i)=>`<button class="record at${i}" data-act="${['prev','tools','next'][i]}" aria-label="${['上一首','展开或收起封面工具','下一首'][i]}">${cover(s)}</button>`).join('')}
    </div>
    <div class="toolShade ${state.tools?'opened':''}">${overlayLabels.map(([act,label,ico,on])=>`<button data-act="${act}" class="${on?'hot':''}" ${state.tools?'':'tabindex="-1"'}>${icon(ico,21)}<b>${label}</b></button>`).join('')}</div>
    <div class="precision"><span>精细定位</span><b></b><small></small></div>
  </div>
  <div class="metadata">
    <div class="names">
      <button data-act="album" class="song" title="${esc(t.title)}">${esc(t.title)}</button>
      <button data-act="artist" class="singer">${esc(t.artist)}</button>
    </div>
    ${heartButton()}
  </div>
  <div class="seek" role="slider" tabindex="0" aria-label="播放进度" aria-valuemin="0" aria-valuemax="${t.len}" data-touch="seek">
    <div class="wave graph">${wave}<span class="elapsed" data-fill>${wave}</span><i class="cuePin"></i>${segmentRange()}</div>
    <div class="stamp"><span data-time></span><span data-time="left"></span></div>
  </div>
  <div class="controls">${cmd('library','音乐库','library',22,'subtle')}${cmd('prev','上一首','prev',27,'skip')}${playBtn('mainplay')}${cmd('next','下一首','next',27,'skip')}${cmd('queue','播放队列','queue',23,'subtle')}</div>`;
}
export function musicClock(){
  let marks='';for(let i=0;i<60;i++)marks+=`<i class="${i%5?'':'hour'}" style="transform:rotate(${6*i}deg)"></i>`;
  return `<div class="clockDial">${marks}<i class="hand hours"></i><i class="hand minutes"></i><i class="hand seconds"></i><b></b></div>`
}
export function gear(){
  let teeth='';for(let j=0;j<12;j++)teeth+=`<rect x="30" y="5" width="8" height="10" rx="1" transform="rotate(${j*30} 34 34)"/>`;
  return `<svg width="57" height="57" viewBox="0 0 68 68" fill="currentColor">${teeth}<circle cx="34" cy="34" r="19" stroke="currentColor" stroke-width="10" fill="none"/><path d="M34 34V18M34 34l14 8m-14-8-14 8" stroke="currentColor" stroke-width="5"/><circle cx="34" cy="34" r="9"/><circle cx="34" cy="34" r="4" fill="#2c3136"/></svg>`
}

