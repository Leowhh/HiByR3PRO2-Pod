/**
 * data/home-widgets.ts
 * 由 legacy/index.html 拆分：原行 5223-5293
 */
import { $, constrain, esc, motion, shortTime } from '@/engine/core/dom';
import { namedCover } from '@/engine/core/pins';
import { chargeLabel } from '@/engine/core/power';
import { byId } from '@/engine/data/demo-library';
import { factorySlots, homeApps, itemLabel, itemWidth, launches, slotAt, slotCount, trimSlots, widgets } from '@/engine/data/home';
import { icon } from '@/engine/data/icons';
import { calendarText } from '@/engine/screens/home';
import { cfg, current, state } from '@/engine/state/store';
import { cmd, cover, playBtn } from '@/engine/ui/kit';
import { back } from '@/engine/ui/nav';
import { musicClock } from '@/engine/ui/screen-chrome';

export function homeSlots(){
 if(state.desk)return state.desk.draft.slice();
 const a=cfg.slots;
 if(!Array.isArray(a))return factorySlots.slice();
 const slots=Array(Math.min(a.length,60)).fill(null);
 for(let i=0;i<a.length&&i<60;i++){
  const k=a[i];if(typeof k!=='string'||slots.includes(k)||(!Object.hasOwn(launches,k)&&!Object.hasOwn(widgets,k)))continue;
  if((i%2===1&&itemWidth(k)===2)||slotAt(slots,i)!==i)continue;
  slots[i]=k
 }
 return trimSlots(slots)
}
export function homeWidget(k){
 const t=current(),next=byId.get(state.list[state.list.indexOf(t.id)+1]||state.list[0]);
 if(k==='panel')return homePlayer();
 if(k==='time')return `<button data-act="clock" class="wideTime frost">${musicClock()}<span><b data-clock>${shortTime()}</b><small>${calendarText()}</small></span></button>`;
 if(k==='later')return `<button data-act="queue" class="wNext frost">${cover(next||t)}<span><small>${icon('queue',17)}接下来</small><b class="oneLine">${esc(next?.title||'队列为空')}</b><em class="oneLine">${esc(next?.artist||'')}</em></span></button>`;
 if(k==='smallClock')return `<button data-act="clock" class="wSquare frost"><b data-clock>${shortTime()}</b><small>${(new Date()).getMonth()+1}月${new Date().getDate()}日</small></button>`;
 if(k==='daily'){
   const days=Array.from({length:7},(_,i)=>{let d=new Date();d.setDate(d.getDate()-6+i);return cfg.listenDays[d.toDateString()]||0});
   return `<button data-act="statsPage" class="wNext frost wDaily"><span><small>${icon('low',17)}今日聆听</small><b>${Math.floor(days[6]/60)} 分钟</b></span><i>${days.map((t,i)=>`<em style="height:${Math.max(5,t/Math.max(1,...days)*100)}%"></em>`).join('')}</i></button>`
 }
 const detail=k==='love'?['favorites','heartOn','我喜欢',cfg.favorites.length+' 首']:k==='nap'?['sleep','moon','睡眠定时',state.sleepEnd?'本曲结束':state.sleepAt?'计时中':'未设置']:['battery','battery','电池',chargeLabel()];
 return `<button data-act="${detail[0]}" class="wSquare frost w${k}">${icon(detail[1],25)}<b>${detail[3]}</b><small>${detail[2]}</small></button>`
}
export const launcherKeys=new Set(["music","audiobook","clock","settings","fileManager","library","flow","collections","favorites","folders","search","queue","smart:recent","hires","statsPage","now","eq","voicing","sleep","connect","style","albums","artists","genres","years","rankings","smart:added","smart:frequent"]);
export const clockHands="<svg class=\"tileHands\" aria-hidden=\"true\" xmlns=\"http://www.w3.org/2000/svg\" width=\"80\" height=\"80\" viewBox=\"0 0 80 80\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><g transform=\"translate(40 40)\"><path style=\"transform-origin:0 0;transform:rotate(var(--clockH,304deg))\" d=\"M0 0V-15\" stroke=\"#14161c\" stroke-width=\"3.95\"/></g><g transform=\"translate(40 40)\"><path style=\"transform-origin:0 0;transform:rotate(var(--clockM,51.4deg))\" d=\"M0 0V-22\" stroke=\"#14161c\" stroke-width=\"2.8\"/></g><g transform=\"translate(40 40)\"><path style=\"transform-origin:0 0;transform:rotate(var(--clockS,204deg))\" d=\"M0 6V-26.5\" stroke=\"#ff5026\" stroke-width=\"1.43\"/></g><circle cx=\"40\" cy=\"40\" r=\"2.6\" fill=\"#ff5026\"/></svg>";
export const namedTileType={list:'collections',albums:'albums',artists:'artists',albumArtists:'artists',folders:'folders',genres:'genres',years:'years',decades:'years'};
export function tileGlyph(key){
 const [,sym,tint]=launches[key];
 const art=key.startsWith('pin_')?namedCover(key):null;
 const artKey=!art&&key.startsWith('pin_')?(namedTileType[cfg.named[key]?.tab]||'library'):key;
 const drawn=!art&&launcherKeys.has(artKey);
 const glyph=art?cover(art,'pinArt'):drawn?(key==='clock'?clockHands:''):icon(sym,32,2);
 return `<i class="glyph glyph-${sym}" style="--ink:${tint}"${drawn?' data-art="'+esc(artKey)+'" data-finish="'+cfg.glass+'"':''} aria-hidden="true">${glyph}</i>`
}
export function homePlayer(){
 const t=current();
 return `<div class="glassPlayer frost" data-touch="mini">
 <button class="glCover" data-act="now" aria-label="进入播放页">${cover(t)}</button>
 <div class="glMeta"><button class="glTitle" data-act="now"><strong class="oneLine">${esc(t.title)}</strong><span class="oneLine">${esc(t.artist)}</span></button>
 ${cmd('queue','播放队列','queue',19,'glQueue')}
 <div class="glTransport">${cmd('prev','上一首','prev',22)}${playBtn('gPlay')}${cmd('next','下一首','next',22)}</div></div>
 <i class="glProgress"><i data-fill></i></i></div>`
}
export function behind(mode=cfg.paper){
 const t=current();
 const art=mode===2?cover(t,'glBack'):'';
 return `<div class="behind sky${mode}" aria-hidden="true">${art}</div>`
}
export function deskCell(slots,i,edit){
 if(slotAt(slots,i)!==i)return '';
 const k=slots[i],w=itemWidth(k),label=itemLabel(k),widget=!!widgets[k],shortcut=!widget&&!homeApps[k],selected=edit&&edit.sel===i;
 const pos=`grid-column:${i%2+1}/span ${w};grid-row:${Math.floor((i%6)/2)+1}`;
 const inner=!k?'':widget?homeWidget(k):`<button class="homeIcon" data-act="launch:${k}" aria-label="${esc(label)}${shortcut?'快捷方式':''}">${tileGlyph(k)}${shortcut?'<i class="shortcutMark" aria-hidden="true"><svg viewBox="0 0 16 16" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M3.75 12.25 12.25 3.75M5.1 3.75h7.15v7.15"/></svg></i>':''}<span>${esc(label)}</span></button>`;
 if(!edit&&!k)return '';
 return `<div class="slot ${w===2?'wide':''} ${selected?'picked':''} ${!k?'vacant':''}" style="${pos}" data-slot="${i}"${k?` data-motion="${esc(k)}"`:``}>
  <div class="slotFace" ${edit?'inert':''}>${inner}</div>${edit?`<button data-act="slotPick:${i}" class="pickArea" aria-label="${esc(label)}，第 ${i%6+1} 格" aria-pressed="${!!selected}">${!k?icon('plus',23):''}</button>${k?`<button class="dropIt" aria-label="移除${esc(label)}" data-act="unslot:${i}"><i></i></button>`:''}`:''}
 </div>`
}
export function pageHome(){
 const slots=homeSlots(),d=state.desk,len=slotCount(slots),count=d?Math.min(10,len+1):len;
 state.flip=constrain(state.flip,0,count-1);
 const all=Array.from({length:count},(_,i)=>i);
 return `<div class="desktop glass${cfg.glass} ${d?'rearrange':''}">
  ${behind()}
  ${d?`<div class="deskTop">${cmd('deskCancel','取消编辑','close',20)}${cmd('deskUndo','撤销上一步','rewind',20,d.past.length?'':'faint')}<button data-act="deskAdd">${icon('plus',18)} 添加</button><button class="deskDone" data-act="deskDone">完成</button></div>`:''}
  ${d?'':'<div class="homeContent">'}
  <div class="homePages">${all.map(p=>`<div class="launch" aria-label="主屏第 ${p+1} 页">${Array.from({length:6},(_,i)=>deskCell(slots,6*p+i,d)).join('')}</div>`).join('')}</div>
  ${count>1?`<div class="homeDots">${all.map(i=>`<button data-act="homePage:${i}" aria-label="主屏第 ${i+1} 页"></button>`).join('')}</div>`:''}
  ${d?`<div class="deskFoot">${cmd('deskPrev','上一页','back',18)}<button class="deskGuide" data-act="deskOptions">${d.pending?'放置「'+esc(Array.from(itemLabel(d.pending)).slice(0,9).join(''))+'」':d.sel!=null?'点位置或拖动':'拖动排序 · 点 − 移除'} ${icon('more',17)}</button>${cmd('deskNext','下一页','right',18)}</div>`:!slots.length?'<button class="emptyDesk frost" data-act="editHome">＋ 编辑主屏幕</button>':''}
  ${d?'':'</div>'}</div>`
}
