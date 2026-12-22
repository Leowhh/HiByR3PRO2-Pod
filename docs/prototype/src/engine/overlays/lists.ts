/**
 * overlays/lists.ts
 * 由 legacy/index.html 拆分：原行 4424-4478
 */
import { el, esc } from '@/engine/core/dom';
import { listIndices4 } from '@/engine/core/library-nav';
import { pinNameChanged } from '@/engine/core/pins';
import { makeList } from '@/engine/core/prefs-model';
import { listChange4 } from '@/engine/core/queue-model';
import { byId } from '@/engine/data/demo-library';
import { tray } from '@/engine/overlays/quick';
import { cfg, scene, state } from '@/engine/state/store';
import { norm4 } from '@/engine/ui/extensions';
import { toast } from '@/engine/ui/kit';
import { closeOverlay } from '@/engine/ui/nav';
import { paint } from '@/engine/ui/render';
import { cmd } from '@/engine/ui/kit';
import { savePoint, savePrefs } from '@/engine/core/save';

// A shelf keeps its playlist object so prepending a new playlist cannot retarget a back gesture.
export function listPicker(data){
  return tray('加入歌单 · '+data.ids.length+' 首',[
    ['nameList','新建歌单','plus'],...listIndices4().map(([p,i])=>['toList:'+i,p.name,'queue',data.ids.every(id=>p.ids.includes(id))])
  ])
}
export function uniqueName(label='我的歌单'){
  let i=1,n=label+' '+i;
  while(cfg.lists.some(p=>p.name===n))n=label+' '+(++i);
  return n
}
export function listInput(data){
  const title=data.edit?'重命名歌单':'新建歌单';
  const proposed=data.edit?data.edit.name:data.label&&!cfg.lists.some(p=>p.name===data.label)?data.label:uniqueName();
  return `<div class="veil" data-act="close"></div>
    <div class="tray naming" role="dialog" aria-label="${title}" data-touch="tray">
     <div class="trayH"><strong>${title}</strong>${cmd('close','取消','close',19)}</div>
     <input id="playlistName" type="text" value="${esc(proposed.slice(0,36))}" maxlength="36" autocomplete="off" enterkeyhint="done" aria-label="歌单名称">
     <div id="listAlert" role="status"></div><button class="confirmList" data-act="listSubmit">${data.edit?'完成':'创建并加入 '+data.ids.length+' 首'}</button>
    </div>`
}

export function commitList(){
  const ctx=state.shade,n=el('playlistName');if(!n||state.overlay!=='nameList')return;
  const name=n.value.trim();
  if(!name||cfg.lists.some(p=>p!==ctx.edit&&norm4(p.name)===norm4(name))){
    const hint=el('listAlert');
    hint.textContent=name?'已经有同名歌单':'请填写歌单名';n.focus();n.select();return
  }
  closeOverlay();
  if(ctx.edit){
    const old=ctx.edit.name;ctx.edit.name=name;pinNameChanged(old,name);
    for(const s of state.stack)if(s.savedList===ctx.edit)s.label=name;
    if(state.source===old){state.source=name;savePoint()}
    savePrefs();paint();toast('已重命名');return
  }
  const label=makeList(name,ctx.ids),created=cfg.lists[0];paint();
  toast('已加入「'+label+'」',()=>{cfg.lists=cfg.lists.filter(p=>p!==created);savePrefs();paint()})
}
export function addToList(ids,list){
  const existing=new Set(list.ids);
  const fresh=[...new Set(ids)].filter(id=>byId.has(id)&&!existing.has(id));
  if(!fresh.length){toast('已在这张歌单里');return}
  const before=list.ids;
  if(!listChange4(list,[...before,...fresh]))return;paint();
  toast('已加入 '+fresh.length+' 首',()=>{list.ids=before;savePrefs();paint()})
}
export function dropFromList(id){
  const list=scene().savedList;if(!list)return;
  const old=list.ids;list.ids=list.ids.filter(v=>v!==id);
  savePrefs();paint();
  toast('已从歌单移除',()=>{list.ids=old;savePrefs();paint()})
}

