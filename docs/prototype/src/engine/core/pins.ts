/**
 * core/pins.ts
 * 由 legacy/index.html 拆分：原行 6458-6539
 */
import { tap, toLibrary } from '@/engine/core/actions';
import { $ } from '@/engine/core/dom';
import { crcId } from '@/engine/core/files';
import { listFor, tabs } from '@/engine/core/library';
import { groupKey, groupTracks, visibleMusic } from '@/engine/core/music-model';
import { byId } from '@/engine/data/demo-library';
import { homeSlots } from '@/engine/data/home-widgets';
import { itemLabel, launches, musicShort, slotAt } from '@/engine/data/home';
import { openLayer } from '@/engine/overlays/layer';
import { tray } from '@/engine/overlays/quick';
import { beginDesktop } from '@/engine/screens/desktop';
import { keys } from '@/engine/stage/index';
import { cfg, scene, state } from '@/engine/state/store';
import { entries } from '@/engine/ui/guide';
import { toast } from '@/engine/ui/kit';
import { goHome, navigate } from '@/engine/ui/nav';
import { paint } from '@/engine/ui/render';

// Named shortcuts retain the identity of the destination, not a copy of its tracks.
export const categoryPins={
 albums:['专辑','disc','#4b6897'],artists:['歌手','artist','#8d6de9'],genres:['流派','tags','#f89429'],years:['发行年份','day','#298799'],
 rankings:['评分','starFill','#fc883b'],'smart:added':['最近添加','plus','#299353'],'smart:frequent':['最常播放','frequent','#814cd7']
};

export const pinKeys={'allSongs':'library','ratings':'rankings'};
export const namedTypes=['albums','artists','albumArtists','folders','genres','years','decades','composers','formats','list'];

export function validPin(p){return p&&namedTypes.includes(p.tab)&&typeof p.name==='string'&&p.name.length<=520&&p.name.length>0&&typeof p.key==='string'&&p.key.length<=2100}
export function registerPin(k,p){
 if(!validPin(p)||!/^pin_[a-z0-9]{1,18}$/.test(k))return;
 launches[k]=[p.name,p.tab==='list'?'libraryStack':p.tab==='folders'?'folder':p.tab==='albums'?'disc':'musicSolid','#3f74be']
}

export function pinGroup(g){
 const spec={tab:g.tab,name:g.name,key:groupKey(g)};
 if(!validPin(spec)){toast('此内容暂不能添加到主屏');return}
 let code=Object.keys(cfg.named).find(key=>cfg.named[key].tab===spec.tab&&cfg.named[key].key===spec.key);
 if(!code)code='pin_'+crcId(spec.tab+'|'+spec.key);
 cfg.named[code]=spec;registerPin(code,spec);targetPin(code)
}
export function targetPin(key){
 if(!Object.hasOwn(launches,key))return;
 const slots=homeSlots(),idx=slots.indexOf(key);
 if(idx>=0){state.flip=Math.floor(idx/6);goHome();toast('主屏已有此入口');return}
 beginDesktop();
 state.desk.pending=key;state.desk.sel=null;
 const next=Array.from({length:60},(_,i)=>i).find(i=>slotAt(slots,i)===i&&!slots[i]);
 if(next!=null)state.flip=Math.floor(next/6);
 paint();toast('选择放置位置',null,1100)
}
export function namedCover(k){
 const spec=cfg.named[k];if(!spec)return null;
 if(spec.tab==='list'){
  const list=cfg.lists.find(l=>l.name===spec.name);return byId.get(list?.ids.find(id=>byId.has(id)))
 }
 const match=groupTracks(spec.tab,visibleMusic()).find(g=>groupKey(g)===spec.key);
 return byId.get(match?.tracks?.[0])
}
export function useNamed(k){
 const p=cfg.named[k];if(!p)return;
 if(p.tab==='list'){
   const i=cfg.lists.findIndex(l=>l.name===p.name);
   if(i<0){toast('歌单已移除，可以从主屏移除此入口');return}
   state.stack.push({id:'library',tab:'collections'});tap('saved:'+i);return
 }
 const group=groupTracks(p.tab,listFor(p.tab)).find(g=>groupKey(g)===p.key);
 if(!group){openLayer('missingPin');return}
 state.stack.push({id:'library',tab:['artists','albums','folders'].includes(p.tab)?p.tab:'songs'});if(!Object.hasOwn(tabs,p.tab))state.stack.push({id:'subLibrary',by:p.tab});
 navigate('group',{info:group})
}
export function pinNameChanged(old,next){
 for(const [code,p] of Object.entries(cfg.named)){
  if(p.tab==='list'&&p.name===old){p.name=next;p.key='list|'+next;registerPin(code,p)}
 }
}
export function cleanPins(){
 for(const k of Object.keys(cfg.named))if(!(cfg.slots||[]).includes(k)){delete cfg.named[k];delete launches[k]}
}
export function pinTray(name,key){
 if(name==='missingPin')return tray('本机没有对应曲目',[['import','重新选择文件','import'],['editHome','编辑主屏幕','home'],['close','取消','close']]);
 if(name==='pinEntry'){
  const existing=homeSlots().includes(key);
  return tray(itemLabel(key),[[existing?'goPin:'+key:'pin:'+key,existing?'查看主屏位置':'添加到主屏幕',existing?'home':'plus'],['openPin:'+key,'打开'+itemLabel(key),'right']])
 }
 return ''
}
export function pinAction(k,arg,shade){
 switch(k){
  case 'pin':case 'goPin':targetPin(arg);break;
  case 'pinEntry':openLayer(k,arg);break;
  case 'pinGroup':pinGroup(shade);break;
  case 'pinList':pinGroup({tab:'list',name:scene().savedList.name});break;
  case 'openPin':case 'pinVisit':if(arg==='library')toLibrary('songs');else tap(arg==='rankings'?'ratings':arg);break;
  default:return false
 }
 return true
}

Object.assign(musicShort,categoryPins);
Object.assign(launches,categoryPins);
if(!cfg.named)cfg.named={};
for(const [key,pin] of Object.entries(cfg.named))registerPin(key,pin);

