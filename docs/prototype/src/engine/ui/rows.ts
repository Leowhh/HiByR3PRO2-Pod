/**
 * ui/rows.ts
 * 由 legacy/index.html 拆分：原行 3878-3889
 */
import { warmthLabel4 } from '@/engine/core/display';
import { esc, on } from '@/engine/core/dom';
import { proUnit } from '@/engine/core/pro-settings';
import { balanceLabel5 } from '@/engine/core/routing';
import { icon } from '@/engine/data/icons';
import { cfg } from '@/engine/state/store';
import { computePreamp } from '@/engine/ui/kit';

export function listAction(id,title,ico,extra='',arrow=true){
  return `<button class="setRow" data-act="${esc(id)}">${ico?icon(ico,21,1.85):''}<span>${esc(title)}</span>${extra?'<small>'+esc(extra)+'</small>':''}${arrow?icon('right',16):''}</button>`
}
export function toggleRow(id,title,ico,on){
  return `<button class="setRow" data-act="${id}" role="switch" aria-checked="${on}">${ico?icon(ico,20):''}<span>${title}</span><i class="switch ${on?'on':''}"></i></button>`
}
export function slider(id,title,ico,value,min=0,max=100){
  return `<div class="settingSlider"><label for="${id}">${icon(ico,19)}${title}<span data-val="${id}">${id==='warm'?warmthLabel4(value):id==='lrTrim4'?balanceLabel5(value):proUnit(id,value)}</span></label>
  <input id="${id}" type="range" data-slider="${id}" aria-label="${title}" min="${min}" max="${max}" value="${value}"></div>`
}
export function dbLabel(g){return (g>0?'+':'')+g}
export function preampLabel(){return (cfg.preamp?'':'自动  ')+computePreamp()+' dB'}
