/**
 * overlays/layer.ts
 * 由 legacy/index.html 拆分：原行 4154-4204
 */
import { heartIcon4 } from '@/engine/core/artwork';
import { $, $$, el, fire, layer, pages } from '@/engine/core/dom';
import { isSpoken } from '@/engine/core/music-model';
import { toggle } from '@/engine/core/playback';
import { enterQuick } from '@/engine/overlays/quick-sheet';
import { renderResults } from '@/engine/screens/search';
import { cfg, current, isFavorite, scene, state, view } from '@/engine/state/store';
import { anim, clearToast, toast } from '@/engine/ui/kit';
import { keepDragDuringTrackChange } from '@/engine/ui/motion-layout';
import { drawOverlay, paint, syncView } from '@/engine/ui/render';
import { mini } from '@/engine/ui/screen-chrome';
import { savePrefs } from '@/engine/core/save';

export function openLayer(type,data=null){
  clearToast();state.overlay=type;state.shade=data;state.tools=false;setTools();drawOverlay();syncView();
  if(type==='nameList'){el('playlistName').focus({preventScroll:true});el('playlistName').select()}
  anim($('.tray',layer),[{transform:'translateY(95%)'},{transform:'none'}],210);
  if(type==='quick')enterQuick(!!data?.drag);
}
export function setTools(){
  const n=$('.toolShade',pages);if(!n)return;
  n.classList.toggle('opened',state.tools);
  n.inert=!state.tools;
  $$('button',n).forEach(b=>b.tabIndex=state.tools?0:-1)
}
export function refreshTrack(dir){
  if(keepDragDuringTrackChange())return;
  if(view()==='search'&&!state.locked){
    const m=$('.mini',pages);if(m)m.outerHTML=mini();
    renderResults();if(state.overlay==='quick')drawOverlay();syncView()
  }else{
    if(view()==='queue')scene().y=undefined;
    paint('',view()==='queue');
  }
  if(dir&&view()==='now'&&!state.locked&&!isSpoken(current())){
    const strip=$('.page:last-child .strip',pages),dx=state.change||0;
    if(cfg.layout!==0){state.change=0;return}
    if(strip)anim(strip,[{transform:'translateX('+(238*dir+dx)+'px)'},{transform:'translateX(0)'}],245);
    $$('.record .sleeve',pages).forEach((n,k)=>{
      const dist=Math.abs(k-1+dir+dx/238);
      anim(n,[{opacity:1-.52*Math.min(1,dist),transform:'scale('+(1-.125*Math.min(1,dist))+')'},{opacity:k===1?1:.48,transform:k===1?'scale(1)':'scale(.875)'}],245)
    });
    anim($('.metadata',pages),[{opacity:.32,transform:'translateX('+12*dir+'px)'},{opacity:1,transform:'none'}],200)
  }
  state.change=0;
}
export function paintRange(n){
  const p=(+n.value-Number(n.min))/Math.max(.0001,+n.max-Number(n.min))*100;
  n.style.setProperty('--p',p+'%');
}

export function favorite(id){
  const liked=isFavorite(id);
  cfg.favorites=liked?cfg.favorites.filter(i=>i!==id):[id,...cfg.favorites];
  fire('liked4',id,!liked);savePrefs();
  const heart=$('.page:last-child .fave',pages);
  if(heart&&id===state.cur){
    heart.classList.toggle('hot',!liked);
    heart.setAttribute('aria-pressed',String(!liked));heart.setAttribute('aria-label',liked?'喜欢':'取消喜欢');
    heart.innerHTML=heartIcon4(id);
    anim(heart.firstElementChild,[{transform:'scale(.7)'},{transform:'scale(1.18)'},{transform:'none'}],260);
  }else if(['favorites','shelf','collections','library','queue','group','home','music'].includes(view()))paint();
  if(!heart||id!==state.cur)toast(liked?'已从我喜欢移除':'已加入我喜欢')
}
