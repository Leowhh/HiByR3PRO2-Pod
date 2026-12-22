/**
 * ui/guide.ts
 * 由 legacy/index.html 拆分：原行 6540-6604
 */
import { tap } from '@/engine/core/actions';
import { $, $$, el, esc } from '@/engine/core/dom';
import { statsPage } from '@/engine/core/music-model';
import { library } from '@/engine/data/demo-library';
import { icon } from '@/engine/data/icons';
import { options, prefTable } from '@/engine/data/options';
import { showDial4, wheel4 } from '@/engine/device/remote';
import { beginDesktop } from '@/engine/screens/desktop';
import { showStartup } from '@/engine/screens/startup';
import { guides, openSizes } from '@/engine/stage/index';
import { scene, state } from '@/engine/state/store';
import { extraDemos } from '@/engine/ui/extensions';
import { navigate, openDirect } from '@/engine/ui/nav';
import { paint, routes } from '@/engine/ui/render';

// The directory lives outside the 320×480 display. Each entry opens a real route or control.
export const trail={
 library:[],flow:['library'],search:['library'],favorites:['library'],ratings:['library'],statsPage:['library'],local:['settings','manage'],queue:['now'],lyrics:['now'],info:['now'],sleep:['clock'],
 eq:['settings','sound'],studio:['settings','sound'],myEQ:['settings','sound'],sound:['settings'],playPrefs:['settings'],
 general4:['settings'],display:['settings'],style:['settings','display'],lockPrefs:['settings','display'],controls:['settings'],manage:['settings'],about:['settings','general4'],connect:['settings']
};
export const entries=[];
export function launchDemo(id){
 if(id==='startupDark'||id==='startupLight')return showStartup(id==='startupLight');
 if(!id)return;
 if(wheel4.embedded&&!['ipod4','ipodPlay4'].includes(id))showDial4(false);
 if(['editHome','addWidget','addApp','addShortcut'].includes(id)){
  openDirect('home');beginDesktop();if(id!=='editHome')navigate('homeCatalog',{cat:{addWidget:0,addApp:1,addShortcut:2}[id]});return
 }
 if(id==='home'){openDirect('home');return}
 if(id==='lockView'){openDirect('home');tap('previewLock');return}
 if(id==='mainQuick'){openDirect('home');tap('quick');return}
 if(['music','library','folders','albums','artists','collections'].includes(id)){
  state.lastTab=['music','library'].includes(id)?'songs':id;openDirect('library');return
 }
 if(['hires','genres','recent5'].includes(id)){launchDemo('library');tap(id==='recent5'?'smart:recent':id);return}
 if(id==='search'){state.query='';state.kb=true}
 if(id==='library')state.lastTab='songs';
 if(Object.hasOwn(routes,id)||extraDemos.has(id))openDirect(id)
}
export function buildDirectory(term=''){
 const q=term.toLowerCase().replace(/\s+/g,''),found=(...arr)=>!q||arr.join(' ').toLowerCase().replace(/\s+/g,'').includes(q);
 const groups=entries.map(([label,rows],i)=>{
  const match=rows.filter(([id,name,tip,,aliases])=>found(id,label,name,tip,aliases));
  return !match.length?'':`<section id="navSec${i}"><h3>${label}</h3>${match.map(([id,name,tip,ico])=>`<button class="pickDemo" data-feature="${id}"><i>${icon(ico,21)}</i><span><b>${name}</b><small>${tip}</small></span>${icon('right',16)}</button>`).join('')}</section>`
 }).join('');
 let more=[];
 if(q)for(const [page,info] of Object.entries(prefTable()))for(const block of info.blocks)for(const r of block.rows){
   if(found(r.label,r.hint,r.k,r.k?options[r.k]?.join(' '):''))more.push(`<button class="pickDemo" data-reveal="${esc(r.id||r.k)}" data-feature="${page}"><i>${icon(r.glyph||'settings',20)}</i><span><b>${esc(r.label)}</b><small>${info.label} › ${block.title}</small></span>${icon('right',16)}</button>`)
 }
 el('featureList').innerHTML=groups+(more.length?' <section><h3>设置项</h3>'+more.join('')+'</section>':'')||'<p class="hubEmpty">没有匹配的功能。可以试试「均衡器」或「锁屏」。</p>'
}
export function showGuide(start='all'){
 openSizes(false);
 const d=el('help');
 d.innerHTML=`<div class="hubTop"><div class="dialogh"><h2 id="modalTitle">功能导航</h2><button data-ui="close" aria-label="关闭">${icon('close',19)}</button></div>
 <label class="dirInput">${icon('search',18)}<input id="dirQuery" type="search" maxlength="90" aria-label="查找功能" placeholder="查找功能或设置，如「交叉淡化」"></label>
 <div class="dirTabs">${[['all','全部功能'],['guide','操作指南']].map(([id,n])=>`<button data-hub="${id}" aria-pressed="false">${n}</button>`).join('')}</div></div>
 <div id="featureList" class="guideList"></div>

 <div id="howTo" hidden class="guideList">${guides.map(([i,h,p])=>`<div class="guideRow"><i>${icon(i,22)}</i><div><b>${h}</b><p>${p}</p></div></div>`).join('')}</div>
 <div class="guideFoot">内置音乐为合成试听，听书为原创样章。电量、无线与硬件输出为模拟。个人数据留在此浏览器，重新打开网页后需再次选择外部文件。${window.innerWidth<=590?'<div class="mobileMetals">'+el('metals').innerHTML+'</div>':''}</div>`;
 const input=el('dirQuery');
 const change=id=>{
  const guide=id==='guide';el('howTo').hidden=!guide;el('featureList').hidden=guide;
  input.parentElement.hidden=guide;
  $$('[data-hub]',d).forEach(n=>n.setAttribute('aria-pressed',String(id===n.dataset.hub)));
  if(!guide)buildDirectory(input.value);d.scrollTop=0;
 };
 input.oninput=()=>{buildDirectory(input.value);d.scrollTop=0};
 d.onclick=e=>{
  const tab=e.target.closest('[data-hub]');if(tab){change(tab.dataset.hub);return}
  const b=e.target.closest('[data-feature]');if(!b)return;
  d.close();if(wheel4.embedded&&!['ipod4','ipodPlay4'].includes(b.dataset.feature))showDial4(false);
  launchDemo(b.dataset.feature);
  if(b.dataset.reveal){scene().reveal=b.dataset.reveal;scene().y=0;paint('',true)}
 };
 if(!d.open)d.showModal();change(start);
}

