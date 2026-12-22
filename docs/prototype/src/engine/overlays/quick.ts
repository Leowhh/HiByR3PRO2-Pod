/**
 * overlays/quick.ts
 * 由 legacy/index.html 拆分：原行 3945-3992
 */
import { sourceLayer } from '@/engine/core/device-tick';
import { $, esc } from '@/engine/core/dom';
import { sorts } from '@/engine/core/library';
import { modes } from '@/engine/core/playback';
import { toneLayer } from '@/engine/core/tone';
import { byId } from '@/engine/data/demo-library';
import { icon } from '@/engine/data/icons';
import { preamps } from '@/engine/data/tone-presets';
import { featureLayer } from '@/engine/overlays/feature';
import { extraOverlay } from '@/engine/overlays/queue';
import { quickGrid } from '@/engine/overlays/quick-actions';
import { settingsLayer } from '@/engine/overlays/settings';
import { glance4 } from '@/engine/screens/lock';
import { cfg, current, isFavorite, scene, state, view } from '@/engine/state/store';
import { panels4 } from '@/engine/ui/extensions';
import { cmd, cover, playBtn, volume } from '@/engine/ui/kit';
import { slider } from '@/engine/ui/rows';

export function lockScreen(){return glance4()}
export function quickControls(){
 const t=current();
 return `<div class="veil" data-act="close"></div><div class="quick quick5${state.shade?.below?` fromCorner`:``}" data-touch="quick">
   <div class="quickTitle">控制中心 <button class="podTrigger4" data-act="podToggle4">${icon('wheel',18)} iPod 模式</button>${cmd('settings','设置','settings',23)}</div>
   <div class="bar5"><button data-act="now">${cover(t)}<span><b class="oneLine" dir="auto">${esc(t.title)}</b><small class="oneLine" dir="auto">${esc(t.artist)}</small></span></button>${playBtn('barPlay5')}${cmd('next','下一首','next',20)}</div>
   ${slider('volume','音量','speaker',cfg.vol)}
   ${slider('brightness','亮度','sun',cfg.bright,10)}
   ${quickGrid()}
   <button class="sheetClose" data-act="close" aria-label="收起控制中心"><i></i></button></div>`
}
export function songSheet5(t,playing){
 const items=playing?[
  ['addSong:'+t.id,'加入歌单','plus'],['rate:'+t.id,'评分','star'],['info:'+t.id,'歌曲信息','info'],
  ['mode','播放顺序','shuffle'],['speed','播放速度','speed'],['sleep','睡眠定时','moon'],['playPrefs','播放设置','playTune']
 ]:[
  ...(t.id!==state.cur?[['insert:'+t.id,'下一首播放','addnext'],['append:'+t.id,'移至队尾','queue']]:[['album:'+t.id,'查看专辑','disc'],['artist:'+t.id,'查看歌手','artist']]),
  ['addSong:'+t.id,'加入歌单','plus'],['favorite:'+t.id,isFavorite(t.id)?'取消喜欢':'喜欢',isFavorite(t.id)?'heartOn':'heart'],
  ['rate:'+t.id,'评分','star'],['info:'+t.id,'歌曲信息','info']
 ];
 const remove=view()==='queue'&&state.list.length>1?['remove:'+t.id,'从队列移除']:view()==='shelf'&&scene().savedList?['dropSong:'+t.id,'从歌单移除']:null;
 return `<div class="veil" data-act="close"></div><div class="tray actions5" role="dialog" aria-label="${esc(t.title)}" data-touch="tray">
  <div class="trayH">${cover(t)}<span><b class="oneLine">${esc(t.title)}</b><small class="oneLine">${esc(t.artist)}</small></span>${cmd('close','关闭','close',20)}</div>
  <div class="trayList">${items.map(([id,label,ico])=>`<button data-act="${esc(id)}" class="${ico==='heartOn'?'liked5':''}">${icon(ico,23)}<span>${label}</span></button>`).join('')}
  ${remove?`<button class="remove5" data-act="${esc(remove[0])}">${icon('minusCircle',19)}${remove[1]}</button>`:''}</div></div>`
}
export function tray(title,items){
  return `<div class="veil" data-act="close"></div>
    <div class="tray" role="dialog" aria-label="${esc(title)}" data-touch="tray">
    <div class="trayH"><strong class="oneLine">${esc(title)}</strong>${cmd('close','关闭','close',19)}</div>
    <div class="trayList">${items.map(([act,txt,ico,selected])=>`<button data-act="${esc(act)}" class="${selected?'hot':''}">${ico?icon(ico,20):''}<span>${esc(txt)}</span>${selected?icon('tick',18):''}</button>`).join('')}</div>
    </div>`;
}
export function overlayContent(){
  if(panels4.has(state.overlay))return panels4.get(state.overlay)(state.shade);
  const t=byId.get(state.shade)||current();
  switch(state.overlay){
    case 'quick':return quickControls();
    case 'sort':return tray('歌曲排序',sorts.map((s,i)=>['order:'+i,s,'',cfg.sort===i]));
    case 'preamp':return tray('预放大',preamps.map((s,i)=>['gain:'+i,i?s+' dB':'自动','',cfg.preamp===i]));
    case 'mode':return tray('播放顺序',[...modes.map((s,i)=>['loop:'+i,s,['queue','repeat','single'][i],!cfg.random&&cfg.loop===i]),['rnd:song','随机播放','shuffle',cfg.random]]);
    case 'playing5':return songSheet5(current(),true);

    case 'song':return songSheet5(t,false);
  }
  return settingsLayer(state.overlay,state.shade)||featureLayer(state.overlay,state.shade)||toneLayer(state.overlay,state.shade)||sourceLayer(state.overlay,state.shade)||extraOverlay(state.overlay,state.shade);
}

