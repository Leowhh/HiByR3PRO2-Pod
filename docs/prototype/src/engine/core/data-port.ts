/**
 * core/data-port.ts
 * 由 legacy/index.html 拆分：原行 6382-6457
 */
import { $ } from '@/engine/core/dom';
import { appKey } from '@/engine/core/persistence';
import { registerPin, validPin } from '@/engine/core/pins';
import { legacyRatings5 } from '@/engine/core/ratings';
import { invalidateLibrary4 } from '@/engine/core/scan';
import { normalizeTone, saveBlob } from '@/engine/core/tone';
import { upgradeSlots5 } from '@/engine/core/upgrade';
import { readListeningPresets } from '@/engine/core/voicing';
import { homeSlots } from '@/engine/data/home-widgets';
import { preamps } from '@/engine/data/tone-presets';
import { openLayer } from '@/engine/overlays/layer';
import { keys } from '@/engine/stage/index';
import { cfg } from '@/engine/state/store';
import { entries } from '@/engine/ui/guide';
import { toast } from '@/engine/ui/kit';
import { paint } from '@/engine/ui/render';
import { savePrefs } from '@/engine/core/save';

// Export only portable choices, no media bytes, local paths, mounted files, network peers or photos.
export const portable=['favorites','ratings','entityRatings','lists','marks','longPositions','localModes','lineOffsets','stats','listenBySong','listenDays','listenTotal','tonePresets','ownPresets','listeningPresets'];
export function exportData(){
 const packet={format:'R3-listening/1',createdAt:new Date().toISOString()};
 for(const k of portable)packet[k]=cfg[k];
 packet.layout=homeSlots();packet.named=cfg.named
 saveBlob('R3-资料-'+new Date().toISOString().slice(0,10)+'.json',JSON.stringify(packet,null,2),'application/json')
}
export function validatedCopy(x){
 const require=ok=>{if(!ok)throw Error('格式不符')};
 const line=v=>typeof v==='string'&&v.length>0&&v.length<=120&&v.trim().length>0;
 const id=k=>typeof k==='string'&&/^(?:d[0-9]+t[0-9]+|l[a-z0-9]+(?:_[a-f0-9]{32})?(?:c[0-9]+)?|story[01])$/.test(k);
 const safeVal=(v,m=1e11)=>Number.isFinite(v)&&v>=0&&v<=m;
 const array=v=>Array.isArray(v)&&v.length<=50000;
 const ids=v=>{require(array(v)&&v.every(id));return [...new Set(v)]};
 const plain=v=>v&&typeof v==='object'&&!Array.isArray(v);
 require(plain(x)&&x.format==='R3-listening/1'&&Array.isArray(x.favorites)&&Array.isArray(x.lists));
 const data={favorites:ids(x.favorites),lists:x.lists.map(p=>{require(line(p.name));return {name:p.name,ids:ids(p.ids)}})};
 const types={
  ratings:v=>Number.isInteger(v)&&v>=1&&v<=5,entityRatings:v=>Number.isInteger(v)&&v>=1&&v<=5,
  stats:v=>plain(v)&&Number.isSafeInteger(v.at)&&Number.isSafeInteger(v.count)&&v.count>=0,
  marks:v=>array(v)&&v.every(item=>safeVal(item)),longPositions:v=>safeVal(v),
  localModes:v=>['audiobook','podcast'].includes(v),lineOffsets:v=>Number.isFinite(v)&&Math.abs(v)<=120,
  listenDays:v=>safeVal(v),listenBySong:v=>safeVal(v)
 };
 for(const [key,valid] of Object.entries(types)){
   const obj=x[key]??{};require(plain(obj));
   data[key]=Object.fromEntries(Object.entries(obj).map(([k,v])=>{
    require((key==='entityRatings'?/^(albums|artists|albumArtists)\|/.test(k)&&k.length<=1100:key==='listenDays'?/^[a-zA-Z]{3} [A-Za-z]{3} \d{2} \d{4}$/.test(k):id(k))&&valid(v));
    return [k,key==='stats'?{count:v.count,at:v.at}:v]
   }))
 }
 data.listenTotal=safeVal(x.listenTotal)?x.listenTotal:0;
 data.listeningPresets=readListeningPresets(x.listeningPresets||[]);
 data.tonePresets=(x.tonePresets||[]).map(item=>{require(line(item.name));return {name:item.name,profile:normalizeTone(item.profile)}});
 data.ownPresets=(x.ownPresets||[]).map(p=>{
  require(line(p.title)&&Number.isInteger(p.preamp)&&p.preamp>=0&&p.preamp<preamps.length&&Array.isArray(p.gains)&&p.gains.length===5&&p.gains.every(g=>Number.isInteger(g)&&Math.abs(g)<=12));
  return {title:p.title,gains:p.gains,preamp:p.preamp}
 });
 if(x.layout){
  const pins=x.named||{};require(plain(pins)&&Object.entries(pins).every(([k,p])=>/^pin_[a-z0-9]{1,18}$/.test(k)&&validPin(p)));
  data.named=Object.fromEntries(Object.entries(pins).map(([k,p])=>[k,{name:p.name,tab:p.tab,key:p.key}]));
  data.layout=upgradeSlots5(x.layout,pins,true)
 }
 return data
}
export async function restoreData(file){
 if(file.size>3*1024*1024){toast('请选择 3 MB 以内的备份');return}
 try{const raw=await file.text(),x=raw.startsWith('#R3-Ratings')?legacyRatings5(raw):validatedCopy(JSON.parse(raw));openLayer('dataReady',x)}
 catch{toast('无效的资料备份，原资料未改动',null,2400)}
}
export function mergeData(data,layout=false){
 const combined={...cfg},before={};
 for(const k of portable)before[k]=cfg[k];before.slots=cfg.slots;before.named=cfg.named;
 combined.favorites=[...new Set([...cfg.favorites,...data.favorites])];
 combined.lists=cfg.lists.map(p=>({name:p.name,ids:[...p.ids]}));
 for(const list of data.lists){
  const item=combined.lists.find(p=>p.name===list.name);
  if(item)item.ids=[...new Set([...item.ids,...list.ids])];else combined.lists.push(list)
 }
 for(const name of ['ratings','entityRatings','longPositions','localModes','lineOffsets','stats','listenDays','listenBySong','marks']){
  combined[name]={...data[name],...cfg[name]};
  if(name==='marks')for(const k of Object.keys(data.marks))combined.marks[k]=[...new Set([...(cfg.marks[k]||[]),...data.marks[k]])].sort((a,b)=>a-b);
 }
 combined.listenTotal=Math.max(data.listenTotal,cfg.listenTotal);
 for(const [k,name] of [['ownPresets','title'],['tonePresets','name'],['listeningPresets','name']]){
  combined[k]=[...cfg[k]];for(const item of data[k]||[])if(!combined[k].some(p=>p[name]===item[name]))combined[k].push(item)
 }
 if(layout&&data.layout){combined.slots=data.layout;combined.named=data.named}
 try{localStorage.setItem(appKey+'.prefs',JSON.stringify(combined))}
 catch{toast('本机存储空间不足，未合并资料');return}
 Object.assign(cfg,combined);invalidateLibrary4();for(const [k,p] of Object.entries(cfg.named))registerPin(k,p);savePrefs();paint();toast('资料已合并',()=>{Object.assign(cfg,before);invalidateLibrary4();for(const [k,p] of Object.entries(cfg.named))registerPin(k,p);savePrefs();paint()},3600)
}

