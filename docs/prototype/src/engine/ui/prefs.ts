/**
 * ui/prefs.ts
 * 由 legacy/index.html 拆分：原行 5549-5627
 */
import { note } from '@/engine/core/audio-engine';
import { $, $$, el, esc, on, screen, shortTime } from '@/engine/core/dom';
import { toggle } from '@/engine/core/playback';
import { inactiveRow, playCard, prefHeaderRight, proHero, proPages } from '@/engine/core/pro-settings';
import { icon } from '@/engine/data/icons';
import { field, options, ownWall, prefRoutes, prefTable } from '@/engine/data/options';
import { homeSample4 } from '@/engine/device/launcher';
import { lockBackground } from '@/engine/overlays/settings';
import { row } from '@/engine/screens/library';
import { keys, root, screenScale } from '@/engine/stage/index';
import { cfg, current, scene, view } from '@/engine/state/store';
import { entries } from '@/engine/ui/guide';
import { anim, cmd, cover } from '@/engine/ui/kit';
import { back } from '@/engine/ui/nav';
import { routes } from '@/engine/ui/render';
import { slider } from '@/engine/ui/rows';
import { topbar } from '@/engine/ui/screen-chrome';

export const albumOrders=['专辑名称','歌手','最近添加','最常播放','发行年份','专辑评分','随机'];
export const randomTitle=()=>'随机播放';
export const currentPref=(k,table=prefTable())=>Object.values(table).flatMap(page=>page.blocks.flatMap(b=>b.rows)).find(r=>r.k===k);
export function prefRow(r){
 if(r.intro)return playCard(r,true);
 if(r.hub)return playCard(r);
 if(r.inactive)return inactiveRow(r);
 if(r.custom)return r.custom();

 if(r.range){
   const v=r.k==='brightness'?cfg.bright:cfg[r.k];
   return slider(r.k,r.label,r.glyph,v,r.min,r.max)
 }
 const badge=r.glyph?`<i class="prefGlyph" style="--badge:${r.tone}">${icon(r.glyph,18,2)}</i>`:'';
 const toggle=r.flag?`<i class="switch ${cfg[r.k]?'on':''}"></i>`:'';
 const heading=r.flag?`role="switch" aria-checked="${!!cfg[r.k]}"`:'';
 return `<button data-act="${esc(r.id)}" class="prefRow" ${heading}>${badge}<span>${esc(r.label)}</span>${r.value?`<small>${esc(r.value)}</small>`:''}${r.flag?toggle:icon('right',14,2.4)}</button>`
}
export function category(title,contents,note=''){
 return `<section class="pSection">${title?`<h3>${esc(title)}</h3>`:''}<div class="pGroup">${contents}</div>${note?`<p>${esc(note)}</p>`:''}</section>`
}
export function preferencesPage(key){
 const page=prefTable()[key],root=key==='settings';
 const header=root?topbar('设置',cmd('searchPrefs','搜索设置','search',23),'back','prefHeader'):topbar(page.label,prefHeaderRight(key));
 const body=page.blocks.filter(b=>b.rows.length).map(b=>b.rows.length===1&&b.rows[0].free?b.rows[0].custom():category(b.title,b.rows.map(prefRow).join(''),b.note)).join('');
 return header+`<div class="scroll pList" data-touch="scroll">${prefHero(key)}${body}</div>`
}
export function prefHero(key){
 if(key==='style')return homeSample4();
 if(proPages.has(key))return proHero(key);
 if(key==='lockPrefs')return `<button data-act="previewLock" class="lockPeek">${lockBackground()}${cfg.lockTime?`<b>${shortTime()}</b>`:''}${cfg.lockLook?cover(current()):icon('lock',20)}<span>预览${icon('right',15)}</span></button>`;
 return ''
}
export function prefResults(value){
 const q=value.trim().toLowerCase(),table=prefTable(),matches=[];
 if(!q)return `<div class="suggest"><h3>常用设置</h3>${['USB','LED','NOS','DSD','听感调校','均衡器','增益','无缝播放','蓝牙','音量','转轮','壁纸'].map(s=>`<button data-act="kw:${s}">${s}</button>`).join('')}</div>`;
 // Prefer a direct setting name. Search possible values only when no name matches.
 const direct=r=>[r.label,r.hint].join(' ').toLowerCase().includes(q);
 const primary=Object.values(table).some(t=>t.blocks.some(b=>b.rows.some(r=>!r.skipSearch&&direct(r))));
 for(const [key,p] of Object.entries(table)){
  const matched=p.blocks.flatMap(b=>b.rows.filter(r=>{
    if(r.skipSearch)return false;

    return direct(r)||!primary&&r.k&&options[r.k]?.join(' ').toLowerCase().includes(q)
  }));
  if(!matched.length)continue;
  matches.push(category(p.label,matched.map(r=>prefRow(field(['mode','speed','sleep'].includes(r.id)?r.id:'prefHit:'+key+'|'+(r.id||r.k),r.label,r.glyph||'settings',6,r.value))).join('')))
 }
 return matches.join('')||'<div class="noMatch">没有匹配的设置</div>'
}
export function findSettings(){
 return `<div class="queryHead">${cmd('back','返回','back',22)}<label>${icon('search',19)}<input type="search" placeholder="搜索设置" aria-label="搜索设置" id="settingQ" maxlength="42" value="${esc(scene().query||'')}"></label>${cmd('kw:','清空','close',20)}</div><div class="scroll pList" id="prefResults" data-touch="scroll">${prefResults(scene().query||'')}</div>`
}
export function updateQuery(v){
 const n=el('settingQ');if(!n)return;
 scene().query=v;n.value=v;el('prefResults').innerHTML=prefResults(v);el('prefResults').scrollTop=0
}
export function attachPrefs(n){
 if(!prefRoutes.includes(view()))return;
 n.classList.add('prefs');n.classList.toggle('settingsPage',view()==='settings');
 if(view()==='searchPrefs'){
   const field=$('#settingQ',n);
   field.addEventListener('input',()=>updateQuery(field.value));if(!scene().query)field.focus({preventScroll:true})
 }
 const target=scene().reveal;
 if(target){
    const hit=$$('[data-act],input,[data-waiting]',n).find(b=>b.dataset.act===target||b.dataset.slider===target||b.dataset.waiting===target);
    if(hit){
      const box=$('.pList',n);const row=hit.closest('.settingSlider')||hit;
      box.scrollTop+=(row.getBoundingClientRect().top-box.getBoundingClientRect().top)/screenScale-78;
      anim(row,[{backgroundColor:'var(--hit)'},{backgroundColor:'var(--hit)',offset:.6},{backgroundColor:'transparent'}],1270)
    }
    delete scene().reveal
 }
}

for(const key of Object.keys(prefTable()))routes[key]=()=>preferencesPage(key);
routes.searchPrefs=findSettings;
if(ownWall&&ownWall.startsWith('data:image/jpeg;base64,'))screen.style.setProperty('--ownpic','url('+ownWall+')');

