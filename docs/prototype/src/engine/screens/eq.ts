/**
 * screens/eq.ts
 * 由 legacy/index.html 拆分：原行 3890-3914
 */
import { updateSound } from '@/engine/core/audio-engine';
import { $, $$, constrain, esc, screen } from '@/engine/core/dom';
import { down } from '@/engine/core/gestures';
import { step, toggle } from '@/engine/core/playback';
import { outputName } from '@/engine/core/prefs-model';
import { icon } from '@/engine/data/icons';
import { bandNames, bands, presets } from '@/engine/data/tone-presets';
import { eqHeader4 } from '@/engine/screens/eq-bank';
import { keys } from '@/engine/stage/index';
import { cfg } from '@/engine/state/store';
import { cmd, tuneName } from '@/engine/ui/kit';
import { dbLabel, listAction, preampLabel, slider, toggleRow } from '@/engine/ui/rows';
import { savePrefs } from '@/engine/core/save';

export function pageEQ(){
  return `${eqHeader4(1,cmd('eqOptions','音效选项','more',21))}
    <div class="equalizer">
    ${toggleRow('eqSwitch','启用五段均衡','',cfg.eqOn)}
    <div class="presets">${Object.keys(presets).map(name=>`<button class="${name===tuneName()?'chosen':''}" data-act="preset:${name}">${name}</button>`).join('')}</div>
    <div class="faders">
    ${bands.map((freq,k)=>`<div class="channel" data-touch="band" data-band="${k}">
      <output>${dbLabel(cfg.gains[k])}</output><div class="fader" style="--val:${cfg.gains[k]}"><span></span><b></b></div>
      <input type="range" min="-12" max="12" step="1" value="${cfg.gains[k]}" data-slider="eq${k}" aria-label="${freq} 赫兹，增益分贝" aria-orientation="vertical">
      <small>${bandNames[k]}</small></div>`).join('')}</div>
    ${listAction('preamp','预放大','',preampLabel())}
    <button class="eqOutput" data-act="output">${icon('phones',15)} ${cfg.perOutput?esc(outputName()):'通用配置'} ${icon('down',14)}</button>
    </div>`;
}
export function updateBand(i,v,commit=false){
  cfg.peqOn=false;cfg.gains[i]=constrain(Math.round(v),-12,12);cfg.eqOn=true;
  const c=$('.channel[data-band="'+i+'"]',screen);
  if(!c)return;
  $('output',c).textContent=dbLabel(cfg.gains[i]);$('input',c).value=cfg.gains[i];
  $('.fader',c).style.setProperty('--val',cfg.gains[i]);
  $('.equalizer .switch',screen).classList.add('on');$('.equalizer [role=switch]',screen).setAttribute('aria-checked','true');
  $$('.presets button',screen).forEach(n=>n.classList.toggle('chosen',n.textContent===tuneName()));
  $('.equalizer .setRow small',screen).textContent=preampLabel();
  if(commit){updateSound();savePrefs()}
}
