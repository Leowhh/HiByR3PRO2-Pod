/**
 * screens/search.ts
 * 由 legacy/index.html 拆分：原行 3807-3832
 */
import { $, el, esc } from '@/engine/core/dom';
import { keyboard, selectKeys4 } from '@/engine/core/typing';
import { icon } from '@/engine/data/icons';
import { field } from '@/engine/data/options';
import { searchRows } from '@/engine/screens/library';
import { cfg, state } from '@/engine/state/store';
import { cmd } from '@/engine/ui/kit';
import { back } from '@/engine/ui/nav';
import { paint } from '@/engine/ui/render';
import { mini } from '@/engine/ui/screen-chrome';
import { savePrefs } from '@/engine/core/save';

export function fullKeyboard4(){
  return `<div class="keyboard">
    ${['qwertyuiop','asdfghjkl','zxcvbnm'].map((s,i)=>`<div>${s.split('').map(c=>`<button data-act="type:${c}">${c}</button>`).join('')}${i===2?cmd('del','退格','erase',20):''}</div>`).join('')}
    <div class="bottomkeys"><button data-native data-k4="page:pad">九键</button><button data-act="space">空格</button><button data-act="searchGo">搜索</button></div>
  </div>`
}
export function pageSearch(){
  if(state.kb)selectKeys4('query');
  return `<div class="queryHead">${cmd('back','返回','back',23)}<label>${icon('search',17)}<input id="query" type="search" autocomplete="off" placeholder="歌曲、歌手、专辑" aria-label="搜索音乐库" value="${esc(state.query)}" enterkeyhint="search" inputmode="none" maxlength="80">${cmd('clearQ','清空搜索','close',15)}</label>${cmd('showkb','键盘','keyboard',20)}</div>
    <div id="results" class="scroll ${state.kb?'typing':''}" data-touch="scroll">${searchRows()}</div>${state.kb?keyboard():mini()}`;
}
export function renderResults(){
  const n=el('results');if(!n)return;
  n.innerHTML=searchRows();n.scrollTop=0;
  $('#query').value=state.query;
}
export function bindSearch(n){
  const field=$('#query',n);
  field.addEventListener('input',()=>{state.query=field.value;renderResults()});
  field.addEventListener('focus',()=>{if(!state.kb){state.kb=true;paint()}});
  if(state.kb){field.focus({preventScroll:true});field.setSelectionRange(field.value.length,field.value.length)}
}
export function storeQuery(){
  const q=state.query.trim();if(!q)return;
  cfg.history=[q,...cfg.history.filter(x=>x!==q)].slice(0,10);savePrefs()
}
