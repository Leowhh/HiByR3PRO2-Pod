/**
 * ui/extensions.ts
 * 由 legacy/index.html 拆分：原行 6605-6742
 */
import { showNow, tap } from '@/engine/core/actions';
import { $, constrain, el, esc, on, screen } from '@/engine/core/dom';
import { leaf } from '@/engine/core/files';
import { newQueue, seek, setTrack } from '@/engine/core/playback';
import { byId } from '@/engine/data/demo-library';
import { launches, musicShort } from '@/engine/data/home';
import { icon } from '@/engine/data/icons';
import { acc, options, prefHooks, prefRoutes } from '@/engine/data/options';
import { openLayer } from '@/engine/overlays/layer';
import { tray } from '@/engine/overlays/quick';
import { cfg, current, scene, state, view } from '@/engine/state/store';
import { entries, trail } from '@/engine/ui/guide';
import { cmd, toast } from '@/engine/ui/kit';
import { navigate, remember } from '@/engine/ui/nav';
import { prefRow, preferencesPage } from '@/engine/ui/prefs';
import { paint, routes } from '@/engine/ui/render';
import { topbar } from '@/engine/ui/screen-chrome';
import { savePrefs } from '@/engine/core/save';

// Shared controls for extension pages. Only known actions can be triggered by page data.
export const panels4=new Map(),action4=new Map(),extraDemos=new Map();
export const register=(key,fn)=>{if(action4.has(key))throw Error('Duplicate action '+key);action4.set(key,fn)};

export function extendConfig(entries4){
 for(const [key,value] of Object.entries(entries4))if(cfg[key]===undefined)cfg[key]=value
}
export function declare(id,title,parent,group,tip,ico,renderer,loader){
 if(renderer)routes[id]=renderer;
 trail[id]=parent;
 if(loader)extraDemos.set(id,loader);
 let where=entries.find(e=>e[0]===group);
 if(!where){where=[group,[]];entries.push(where)}
 if(where[1].some(e=>e[0]===id))return;
 where[1].push([id,title,tip,ico||'info'])
}
export function subPref(id,title,parent,group,tip,ico,contents){
 prefRoutes.push(id);prefHooks.push((table,tools)=>{table[id]=tools.leaf(title,contents(tools))});
 declare(id,title,parent,group,tip,ico,()=>preferencesPage(id))
}
export function addActions(records){
 for(const [k,f] of Object.entries(records))register(k,f)
}
export function featurePage(title,html,right='',extra='',bottom=''){
 return topbar(title,right)+`<div class="scroll pList review ${extra} ${bottom?'hasBottom':''}" data-touch="scroll">${html}</div>`+bottom
}
export function persist4(message){savePrefs();paint();if(message)toast(message)}
export function launchSongList(ids,name,go=true,pos=0){
 const list=[...new Set(ids)].filter(id=>byId.has(id));
 if(!list.length){toast('没有可播放的音频');return}
 state.continuation=null;newQueue(list,name,list[0]);setTrack(list[0],go);if(pos>0)seek(pos);showNow()
}
export function hint4(text){return `<p class="fine">${esc(text)}</p>`}
export function button4(act,label,ic='',kind=''){
 return `<button class="action4 ${kind}" data-act="${esc(act)}">${ic?icon(ic,20):''}${esc(label)}</button>`
}
export function line4(act,name,small='',start='',end='',cls=''){
 return `<button data-act="${esc(act)}" class="link4 ${cls}">${start}<span><b dir="auto" class="oneLine">${esc(name)}</b>${small?`<small dir="auto" class="oneLine">${esc(small)}</small>`:''}</span>${end||icon('right',15)}</button>`
}
export function chip4(ico,i=0){return `<i class="chip4" style="--badge:${acc[i]||i}">${icon(ico,20)}</i>`}
export function tabs4(key,labels,current){
 return `<div class="tabs4">${labels.map((n,i)=>`<button data-act="${key}:${i}" aria-pressed="${current===i}">${esc(n)}</button>`).join('')}</div>`
}
export function text4(id,label,value='',type='text',limit=180){
 return `<input type="${type}" class="text4" id="${id}" aria-label="${esc(label)}" placeholder="${esc(label)}" value="${esc(value)}" autocapitalize="off" autocomplete="off" spellcheck="false" maxlength="${limit}">`
}
export function flag4(k,label){return prefRow({k,id:'prefFlag:'+k,label,flag:true})}
export function choice4(k,label){return prefRow({k,id:'prefPick:'+k,label,value:options[k][cfg[k]]})}
export function bottom4(act,title,ic=''){return `<div class="bottom4">${button4(act,title,ic,'solid')}</div>`}
export function fileInput4(id,accept,multiple,handle){
 const input=document.createElement('input');input.hidden=true;input.type='file';input.multiple=multiple;input.id=id;input.accept=accept;
 document.body.appendChild(input);
 input.onchange=async()=>{
  const files=Array.from(input.files);input.value='';if(!files.length)return;
  try{await handle(files)}catch(e){console.warn(id,e);toast('无法读取，请检查所选文件',null,2800)}
 };
 register(id,()=>input.click());return input
}
export function ask4(title,text,ok,fn){
 openLayer('question4',{title,text,ok,fn})
}

export function input4(title,placeholder,value,fn,limit=64){
 openLayer('entry4',{title,placeholder,value,fn,limit});
 const input=el('form4');input.focus({preventScroll:true});input.select()
}

export function digit4($1,n){return String(n).padStart($1,'0')}
export function popup4(title,items){
 openLayer('menu4',{title,items})
}

export function resetTop(){scene().y=0;paint('fade',true)}
export function moment4(ms){
 return new Date(ms).toLocaleTimeString('zh-CN',{hour:'2-digit',minute:'2-digit',hour12:false})
}
export function trackRef4(id){
 const t=byId.get(id);return t?[t.title,t.artist].filter(Boolean).join(' · '):'曲目暂不可用'
}
export function bundlePanel(parent,title,k,at){
 const block=parent.blocks.find(x=>x.title===title);
 if(block&&!block.rows.some(r=>r.id===k.id))block.rows.splice(at??block.rows.length,0,k)
}

export function badge4(label){return `<em class="tag4">${esc(label)}</em>`}
export function hero4(title,body,action='',cls=''){
 return `<section class="element4 ${cls}"><strong dir="auto">${esc(title)}</strong><p>${esc(body)}</p>${action}</section>`
}
export function select4(k,values,at,title){popup4(title,values.map((s,i)=>[k+':'+i,s,'',i===at]))}
export function meter4(percent,id=''){return `<span class="meter4"${id?' id="'+id+'"':''}><i style="width:${constrain(percent,0,100)}%"></i></span>`}
export function extPins(entries4,owner4=musicShort){Object.assign(owner4,entries4);Object.assign(launches,entries4)}
export function norm4(s){return String(s||'').normalize('NFKC').toLowerCase().replace(/[\s\u200b]+/g,'')}
export function name4(t){return t.title||t.path?.split('/').pop().replace(/\.[^.]*$/,'')||'未知曲目'}
export function field4(label,inner){return `<label class="label4"><span>${esc(label)}</span>${inner}</label>`}
export function toggle4(act,label,checked,custom=''){
 return `<button class="prefRow" data-act="${esc(act)}" role="switch" aria-checked="${!!checked}">${custom}<span>${esc(label)}</span><i class="switch ${checked?'on':''}"></i></button>`
}
export function drawOn4(...routes4){
 if(routes4.includes(view())&&!state.off&&!state.overlay&&!state.locked&&!screen.contains(document.activeElement?.closest('input,textarea')))paint()
}
export function cycle4(arr,i){return (i%arr.length+arr.length)%arr.length}
export function note4(title,link='',name=''){
 return `<div class="event4"><b>${esc(title)}</b>${link?`<button data-act="${esc(link)}">${esc(name)}</button>`:''}</div>`
}

export function rejoin4(id,extra={}){
 const ix=state.stack.findLastIndex(s=>s.id===id);
 if(ix<0){navigate(id,extra);return}
 remember();state.stack.length=ix+1;Object.assign(scene(),extra);paint('back',true)
}
export function panel4(key,title,body,cls=''){
 return `<div class="veil" data-act="close"></div><div class="tray ${cls}" data-touch="tray" role="dialog" aria-label="${esc(title)}" data-panel="${key}"><div class="trayH"><strong class="oneLine">${esc(title)}</strong>${cmd('close','关闭','close',19)}</div><div class="trayList expanded4">${body}</div></div>`
}
export function origin4(id,key){return state.stack.findLast(s=>s.id===id)?.[key]}
export function safeObj4(x){return typeof x==='object'&&x&&!Array.isArray(x)?x:{}}
export function section4(rows){return `<section class="pGroup section4">${rows}</section>`}
export function footer4(html){return `<div class="bottom4">${html}</div>`}
export function mark4(text){return `<small class="labelValue4">${esc(text)}</small>`}
export function extRole4(protocol,url){
 try{return new URL(url).protocol.match(protocol)?new URL(url):null}catch{return null}
}
export function textArea4(id,label,value='',limit=5000){return `<textarea id="${id}" class="text4" aria-label="${esc(label)}" placeholder="${esc(label)}" spellcheck="false" maxlength="${limit}">${esc(value)}</textarea>`}
export function slug4(s){return String(s).replace(/[^\p{Letter}\p{Number}_. -]/gu,'_').slice(0,120)}

on('action',(k,arg,old)=>{
 if(!action4.has(k))return false;
 const result=action4.get(k)(arg,old);
 if(result?.catch)result.catch(error=>{console.warn(error);toast('操作未完成，请重试')});
 return true
});
panels4.set('question4',d=>`<div class="veil" data-act="close"></div><div class="tray question4" data-touch="tray" role="dialog" aria-label="${esc(d.title)}"><h3>${esc(d.title)}</h3><p>${esc(d.text)}</p><div class="twin4">${button4('close','取消')}${button4('answer4',d.ok,'','solid')}</div></div>`);
register('answer4',(_,d)=>d?.fn?.());
panels4.set('entry4',d=>`<div class="veil" data-act="close"></div><div class="tray question4" data-touch="tray" role="dialog" aria-label="${esc(d.title)}"><h3>${esc(d.title)}</h3>${text4('form4',d.placeholder,d.value,'text',d.limit)}<div class="twin4">${button4('close','取消')}${button4('submit4','确定','','solid')}</div></div>`);
register('submit4',(_,d)=>d.fn(d.read));
on('direct',id=>{if(extraDemos.has(id)){extraDemos.get(id)();return true}});
panels4.set('menu4',d=>tray(d.title,d.items));
screen.addEventListener('keydown',e=>{
 if(e.key==='Enter'&&!e.isComposing&&e.target.tagName==='INPUT'){
  if(e.target.dataset.enter){e.preventDefault();tap(e.target.dataset.enter)}
 }
});

