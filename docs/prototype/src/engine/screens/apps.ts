/**
 * screens/apps.ts
 * 由 legacy/index.html 拆分：原行 5387-5474
 */
import { tap, toLibrary } from '@/engine/core/actions';
import { $$, constrain, pages } from '@/engine/core/dom';
import { tabs } from '@/engine/core/library';
import { targetPin, useNamed } from '@/engine/core/pins';
import { homeSlots, tileGlyph } from '@/engine/data/home-widgets';
import { factorySlots, homeApps, itemLabel, launches, musicShort, trimSlots } from '@/engine/data/home';
import { openLayer } from '@/engine/overlays/layer';
import { tray } from '@/engine/overlays/quick';
import { beginDesktop, completeDesktop, deskSnapshot, placeSlot } from '@/engine/screens/desktop';
import { cfg, scene, state, view } from '@/engine/state/store';
import { cmd, toast } from '@/engine/ui/kit';
import { positionHome, readLayout, settleLayout } from '@/engine/ui/motion-layout';
import { back, goHome, navigate } from '@/engine/ui/nav';
import { paint, routes } from '@/engine/ui/render';
import { topbar } from '@/engine/ui/screen-chrome';
import { savePrefs } from '@/engine/core/save';

export function openHomeItem(key){
 if(!Object.hasOwn(launches,key))return;
 if(key.startsWith('pin_'))return useNamed(key);
 if(key==='music'||key==='library')return toLibrary(key==='library'?'songs':null);
 if(Object.hasOwn(tabs,key))return toLibrary(key);
 if(homeApps[key]){navigate(key);return}
 if(musicShort[key])state.stack.push({id:'library',tab:key.startsWith('smart:')?'collections':key==='flow'?'albums':'songs'});
 else if(key==='sleep')state.stack.push({id:'clock'});
 else state.stack.push({id:'settings'},...(['eq','voicing'].includes(key)?[{id:'playPrefs'},{id:'sound'}]:key==='style'?[{id:'display'}]:[]));
 tap('pinVisit:'+key)
}
export function deskAction(k,arg){
 if(manageApp(k,arg))return true;
 const d=state.desk;
 if(k==='launch'){openHomeItem(arg);return true}
 if(k==='editHome'){beginDesktop();return true}
 if(!d)return false;
 switch(k){
  case 'deskOptions':openLayer('deskOptions');break;
  case 'deskStyle':completeDesktop(true);navigate('style');break;
  case 'factoryDesk':openLayer('factoryDesk');break;
  case 'doFactory':deskSnapshot();d.draft=factorySlots.slice();d.sel=null;d.pending='';state.flip=0;paint();break;
  case 'deskUndo':{
   const a=d.past.pop();if(!a){toast('没有可撤销的操作');break}
   const before=readLayout();d.draft=a.slots;state.flip=a.flip;d.sel=null;d.pending='';paint();settleLayout(before);break}
  case 'deskCancel':completeDesktop(false);break;
  case 'deskDone':completeDesktop(true);break;
  case 'deskNext':case 'deskPrev':{
   const next=constrain(state.flip+(k==='deskNext'?1:-1),0,$$('.desktop .launch',pages.lastElementChild).length-1);
   if(next===state.flip)toast(k==='deskNext'?'添加项目后可继续翻页':'已经是第一页');
   state.flip=next;positionHome(pages.lastElementChild,true);break}
  case 'deskAdd':d.target=null;navigate('homeCatalog');break;
  case 'supplyTab':scene().cat=+arg;scene().y=0;paint('fade',true);break;
  case 'supply':{
   const here=d.draft.indexOf(arg);
   if(here>=0){d.sel=here;state.flip=Math.floor(here/6);d.pending='';back();break}
   if(d.target!=null){state.stack.pop();placeSlot(arg,d.target)}
   else{d.pending=arg;d.sel=null;back()}
   break}
  case 'unslot':{
   const name=itemLabel(d.draft[+arg]);deskSnapshot();d.draft[+arg]=null;d.sel=null;d.pending='';paint();toast('已从主屏移除「'+name+'」',()=>tap('deskUndo'));break}
  case 'slotPick':{
   const idx=+arg;
   if(d.pending)placeSlot(d.pending,idx);
   else if(d.sel===idx){d.sel=null;paint()}
   else if(d.sel!=null)placeSlot(d.draft[d.sel],idx);
   else if(!d.draft[idx]){d.target=idx;navigate('homeCatalog')}
   else{d.sel=idx;paint()}
   break}
  default:return false
 }
 return true
}
export function appDrawer(){
 const slots=homeSlots();
 return `${topbar('全部应用',cmd('editHome','编辑主屏幕','grid4',21))}
 <div class="scroll onlyApps glass${cfg.glass}" data-touch="scroll">
 ${Object.keys(homeApps).map(key=>{
  const have=slots.includes(key),label=homeApps[key][0];
  return `<div class="singleApp"><button data-act="launch:${key}">${tileGlyph(key)}<span>${label}</span></button>${cmd('manageApp:'+key,have?'管理主屏上的'+label:'添加'+label+'到主屏',have?'more':'plus',20,have?'':'addDesk')}</div>`
 }).join('')}
 </div>`
}

export function appOptions(name,key){
 if(name!=='appOptions')return '';
 return tray(itemLabel(key),[['launch:'+key,'打开','right'],['locateApp:'+key,'查看主屏位置','home'],['removeApp:'+key,'从主屏幕移除','minusCircle']])
}
export function manageApp(k,key){
 if(k==='apps'){navigate('apps',{},'up');return true}
 if(k==='manageApp'){if(homeSlots().includes(key))openLayer('appOptions',key);else targetPin(key);return true}
 if(k==='locateApp'){state.flip=Math.floor(homeSlots().indexOf(key)/6);goHome();return true}
 if(k==='removeApp'){
  const old=homeSlots(),list=old.slice();list[list.indexOf(key)]=null;cfg.slots=trimSlots(list);savePrefs();paint();
  toast('已从主屏移除，应用仍保留',()=>{cfg.slots=old;savePrefs();paint()});return true
 }
 return false
}

routes.apps=appDrawer;

