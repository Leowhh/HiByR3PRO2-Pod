/**
 * core/upgrade.ts
 * 由 legacy/index.html 拆分：原行 10059-10099
 */
import { constrain } from '@/engine/core/dom';
import { keep, migrate5, recall } from '@/engine/core/persistence';
import { factorySlots, itemWidth, launches, slotAt, trimSlots, widgets } from '@/engine/data/home';
import { cfg } from '@/engine/state/store';
import { savePrefs } from '@/engine/core/save';

// Import by value. Never rewrite the preview or the persisted state of an older build.
export const aliases5={podcast:'audiobook',studio:'eq',simple4:'eq',rankAlbums4:'rankings',rankArtists4:'rankings'};
export const retired5=new Set(['store','groove','arcade','extensions','radio','streaming','media','transfer','visuals','artView']);
export function upgradeSlots5(slots,pins=cfg.named,strict=false){
 if(!Array.isArray(slots)||slots.length>60)throw Error('布局无效');
 const next=Array(slots.length).fill(null),seen=new Set();
 slots.forEach((old,i)=>{
  if(!old)return;
  if(typeof old!=='string')throw Error('项目名称无效');
  if(retired5.has(old))return;
  const alias=Object.hasOwn(aliases5,old),id=alias?aliases5[old]:old;
  if(alias&&slots.includes(id))return;
  if(!(Object.hasOwn(launches,id)&&!id.startsWith('pin_')||Object.hasOwn(widgets,id)||Object.hasOwn(pins,id))||
    seen.has(id)||i%2===1&&itemWidth(id)===2||slotAt(next,i)!==i){
   if(strict&&!(alias&&seen.has(id)))throw Error('布局冲突');
   return
  }
  next[i]=id;seen.add(id)
 });
 const result=trimSlots(next);
 return result.length||!slots.some(Boolean)?result:factorySlots.slice()
}

if(Array.isArray(cfg.slots))cfg.slots=upgradeSlots5(cfg.slots);
cfg.randomMode='song';
if(cfg.random)cfg.loop=0;
cfg.albumView=cfg.albumView===1?1:0;
if(![0,1,2,3].includes(cfg.lockPaper))cfg.lockPaper=0;
if(![0,1].includes(cfg.lockLook))cfg.lockLook=1;
cfg.holdBack4=0;
cfg.dialPlace4=0;
cfg.dialStyle4=0;
cfg.wheelBright4=false;
cfg.light=!!cfg.light;
cfg.rimSense4=constrain(Number(cfg.rimSense4)||50,20,120);
cfg.artists4=0;
cfg.flowStyle=0;
cfg.quickSlot=0;
cfg.lang4=0;
cfg.rimFine4=false;
cfg.rimClicks4=false;
for(const k of ['carMode','requireOut','btPause4','btResume4','btReceive4','btVolume4','btSynclink','btCodec4','autoWifi4','peerLevel4','usbPeer4','usbMode','chargeDac','chargeCap','dialLock4','touchBlock4','returnUnlock4','wheelUnlock4','lockedPicture4','showPicture4','lockClockStyle4','layout4','steady4','enlarge4','inlineLyric4','artTime4','albumLinks4','artLog4','artProblems4','ime4','skin4','strip4','statusIcons4','seenCards4','cardKey4','startTo4','bootImage4','bootDelay4','game4','language4','groove4','plugins4','plugin4','arcade4','themes4','sources4','physical4','boot4','setup4','setupDone4','airDevice','visStyle4','visual4','panHome4','longThreshold4'])delete cfg[k];
if(migrate5){
 let copied=true;
 for(const key of ['resume','resume.place','fileResume','fileResume.place','ownWall']){
  const value=recall(key);
  if(value!=null&&!keep(key,value))copied=false
 }
 if(savePrefs()&&copied)keep('initialized',true)
}else keep('initialized',true);

