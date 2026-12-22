/**
 * ui/kit.ts
 * 由 legacy/index.html 拆分：原行 3097-3144
 */
import { artwork4, defaultArt7, monitorArt4, usableArt4 } from '@/engine/core/artwork';
import { updateSound } from '@/engine/core/audio-engine';
import { $$, constrain, easing, el, esc, motion, screen } from '@/engine/core/dom';
import { outputName } from '@/engine/core/prefs-model';
import { lineActive, volumeCap } from '@/engine/core/pro-settings';
import { icon } from '@/engine/data/icons';
import { preamps, presets } from '@/engine/data/tone-presets';
import { paintRange } from '@/engine/overlays/layer';
import { keys } from '@/engine/stage/index';
import { cfg, state } from '@/engine/state/store';
import { renderStatus } from '@/engine/ui/render';
import { savePrefs } from '@/engine/core/save';

export function seeded(n){return ()=>{n=Math.imul(1664525,n)+1013904223|0;return (n>>>0)/4294967296}}
export function anim(node,kf,duration=220,bez=easing){
  if(!node||!node.animate||motion.matches)return null;
  return node.animate(kf,{duration,easing:bez});
}
export function cover(track,cls=''){
  track=usableArt4(track)||{seed:0};
  if(track.pic&&!artwork4.failed.has(track.pic)){
    monitorArt4(track);
    return `<div class="sleeve ${cls}" style="background-image:url(&quot;${esc(track.pic)}&quot;);background-size:cover;background-position:center"></div>`
  }
  if(defaultArt7(track))return `<div class="sleeve localArt ${cls}" role="img" aria-label="默认封面 · 落日回声"></div>`;
  const pos=[0.33,50,99.67];
  return `<div class="sleeve ${cls}" style="background-position:${pos[track.art%3]}% ${pos[Math.floor(track.art/3)]}%"></div>`;
}
export const cmd=(act,label,ico,size=22,cls='',more='')=>`<button class="${cls}" data-act="${esc(act)}" aria-label="${esc(label)}" ${more}>${icon(ico,size)}</button>`;
export const playBtn=cls=>cmd('play',state.playing?'暂停':'播放',state.playing?'pause':'play',cls==='mainplay'?28:20,'toggleplay '+cls);
export const listenBars=()=>`<span class="listenBars" aria-hidden="true"><i></i><i></i><i></i><i></i></span>`;
export const tuneName=()=>Object.keys(presets).find(k=>presets[k].every((g,i)=>g===cfg.gains[i]))||'自定义';
export function computePreamp(){return preamps[cfg.preamp]??-Math.max(0,...cfg.gains)}
export let volumeSave4,noticeTimer, volumeTimer, undoAction=null;
export function toast(msg,undo=null,life=1700){
  clearTimeout(noticeTimer);
  undoAction=undo;
  const node=el('notice');node.innerHTML=`<span>${esc(msg)}</span>`+(undo?' <button data-act="undo">撤销</button>':'');
  node.classList.add('shown');noticeTimer=setTimeout(clearToast,undo?3400:life);
}
export function clearToast(){el('notice').classList.remove('shown');undoAction=null}
export function showVolume(){
  if(state.off)return;
  clearTimeout(volumeTimer);const node=el('volHUD');
  node.innerHTML=`${icon(cfg.vol?'speaker':'mute',19)}<span><i style="width:${cfg.vol}%"></i>${volumeCap()<100?'<em style="left:'+volumeCap()+'%"></em>':''}</span><b>${cfg.vol}</b>`;
  node.classList.add('shown');volumeTimer=setTimeout(()=>node.classList.remove('shown'),1150)
}
export function volume(v,hud=true,route=false){
  if(!route&&lineActive()){
    if(hud||v!==cfg.vol)toast('LO 固定电平 · 切回 PO 可调节');
    $$('[data-slider="volume"]',screen).forEach(n=>{n.value=cfg.vol;paintRange(n)});
    return
  }
  cfg.vol=constrain(Math.round(v),0,volumeCap());
  if(cfg.linked&&cfg.btVolume4)cfg.peerLevel4[cfg.linked]=cfg.vol;
  cfg.outputLevels[outputName()]=cfg.vol;
  if(v>volumeCap()&&hud)toast('已达音量上限 '+volumeCap());updateSound();clearTimeout(volumeSave4);volumeSave4=setTimeout(savePrefs,55);renderStatus();
  $$('[data-val="volume"]',screen).forEach(n=>n.textContent=cfg.vol);
  $$('[data-slider="volume"]',screen).forEach(n=>{n.value=cfg.vol;paintRange(n)});
  if(hud)showVolume();
}
