/**
 * screens/desktop.ts
 * 由 legacy/index.html 拆分：原行 5299-5386
 */
import { $ } from '@/engine/core/dom';
import { initial } from '@/engine/core/library';
import { cleanPins } from '@/engine/core/pins';
import { homeSlots, tileGlyph } from '@/engine/data/home-widgets';
import { homeApps, itemLabel, itemWidth, launches, musicShort, otherShort, rowOf, slotAt, trimSlots, widgets } from '@/engine/data/home';
import { icon } from '@/engine/data/icons';
import { keys } from '@/engine/stage/index';
import { cfg, scene, state, view } from '@/engine/state/store';
import { toast } from '@/engine/ui/kit';
import { readLayout, settleLayout, switchDesktopLayout } from '@/engine/ui/motion-layout';
import { remember } from '@/engine/ui/nav';
import { paint, routes } from '@/engine/ui/render';
import { topbar } from '@/engine/ui/screen-chrome';
import { savePrefs } from '@/engine/core/save';

// The editor keeps a private draft. Deleted shortcuts never touch the destination's data.
export function beginDesktop(sel=null){
 const before=view()==='home'?readLayout():null;
 if(!state.desk)state.desk={draft:homeSlots(),past:[],sel,pending:'',initial:state.flip};
 if(view()!=='home'){state.flip=0;remember();state.stack=[{id:'home'}]}
 paint();switchDesktopLayout(before,true)
}
export function deskSnapshot(){
 const d=state.desk;d.past.push({slots:d.draft.slice(),flip:state.flip});if(d.past.length>28)d.past.shift()
}
export function completeDesktop(save){
 const before=readLayout();
 const d=state.desk;if(!d)return;
 if(save)cfg.slots=trimSlots(d.draft);else state.flip=d.initial;
 cleanPins();if(save)savePrefs();
 state.desk=null;state.overlay='';state.stack=[{id:'home'}];paint();switchDesktopLayout(before,false)
}
export function placement(draft,k,to){
 if(!k||!Number.isInteger(to)||to<0||to>=60)return null;
 const slots=draft.slice(),origin=slots.indexOf(k);
 const size=itemWidth(k);if(size===2)to=rowOf(to);
 // Dropping a single tile onto a wide card trades rows and keeps its neighbor
 // on this page. The full-width card never pushes two half rows off-screen.
 const target=rowOf(to),old=draft[target];
 if(size===1&&origin>=0&&itemWidth(old)===2){
   const source=rowOf(origin),partner=draft[origin^1]||null;
   slots[source]=old;slots[source+1]=null;
   slots[to]=k;slots[to^1]=partner;
   return {slots,origin,to,displaced:[[target,old]]}
 }
 const clear=j=>{slots[j]=null};
 if(origin>=0)clear(origin);
 // Swapping a wide widget trades an entire row when possible. Otherwise keep existing order.
 const displaced=[];
 for(let j=to;j<to+size;j++){
   const idx=slotAt(slots,j);
   if(slots[idx]){displaced.push([idx,slots[idx]]);clear(idx)}
 }
 slots[to]=k;
 const fits=(i,w)=>i>=0&&i+w<=60&&slotAt(slots,i)===i&&!slots[i]&&(w===1||(!(i%2)&&!slots[i+1]));
 for(const [idx,old] of displaced){
   const w=itemWidth(old);let place=origin<0?-1:w===2?rowOf(origin):origin+(idx-to);
   if(!fits(place,w)){
    place=-1;
    for(let offset=0;offset<60;offset++){
     const j=(to+size+offset)%60;if(fits(j,w)){place=j;break}
    }
   }
   if(place===-1)return null;
   slots[place]=old
 }
 return {slots,origin,to,displaced}
}
export function placeSlot(k,to){
 const next=placement(state.desk.draft,k,to);
 if(!next){toast('暂无空间，请先移除一项');return}
 const old=readLayout();commitPlacement(next);settleLayout(old,'',k)
}
export function commitPlacement({slots,origin,to,displaced}){
 const d=state.desk;
 deskSnapshot();d.draft=slots;d.sel=null;d.pending='';state.flip=Math.floor(to/6);paint();
 if(displaced.length&&origin<0)toast('原有项目已自动移位')
}
export function homeCatalog(){
 const tab=scene().cat||0,d=state.desk;
 const group=(label,items,showOwner=false)=>`<h3>${label}</h3><div class="pinList">${(Array.isArray(items)?items:Object.keys(items)).map(key=>{
  const owner=showOwner?(musicShort[key]?'音乐':key==='sleep'?'时钟':'设置'):'';
  const placed=d.draft.includes(key),w=itemWidth(key);
  return `<button data-act="supply:${key}" class="pinLine">${widgets[key]?`<i class="wSource w${key}">${icon(widgets[key][2],23)}</i>`:tileGlyph(key)}<b>${itemLabel(key)}</b>
   <small>${placed?'已添加':widgets[key]?w+' × 1':owner}</small>${icon(placed?'tick':'plus',19)}</button>`
 }).join('')}</div>`;
 const shortcuts=()=>{
  const used=new Set(),section=(label,keys,owner=false)=>group(label,keys.filter(k=>{
   if(used.has(k)||!Object.hasOwn(launches,k))return false;
   used.add(k);return true
  }),owner);
  return section('直达应用内的页面',['favorites','folders','eq','collections','sleep'],true)
   +section('音乐 · 最近与常听',['smart:recent','smart:frequent','smart:added','statsPage','rankings'])
   +section('音乐 · 浏览与播放',Object.keys(musicShort))
   +section('设置 · 声音与系统',Object.keys(otherShort))

 };
 return `${topbar('添加到主屏幕')}<div class="pinTabs">${['小组件','应用','快捷方式'].map((l,i)=>`<button aria-pressed="${tab===i}" data-act="supplyTab:${i}">${l}</button>`).join('')}</div>
 <div class="scroll pList pinBook glass${cfg.glass}" data-touch="scroll">
 ${tab===0?group('选择组件，再点主屏上的位置',widgets):tab===1?group('独立应用',homeApps):shortcuts()}
 <p class="fine">${['横向组件占一整行。拖动或轻点两格交换位置。','移除后可随时重新添加，数据都会保留。','角标 ↗ 表示快捷方式，移除不会删除原有内容。'][tab]}</p></div>`
}

routes.homeCatalog=homeCatalog;

