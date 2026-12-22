/**
 * core/energy.ts
 * 由 legacy/index.html 拆分：原行 10203-10428
 */
import { note } from '@/engine/core/audio-engine';
import { $, $$, constrain, el, on, pad, pages, screen } from '@/engine/core/dom';
import { gesture } from '@/engine/core/gestures';
import { syncLamp } from '@/engine/core/led';
import { isSpoken } from '@/engine/core/music-model';
import { keep, recall, saved } from '@/engine/core/persistence';
import { toggle } from '@/engine/core/playback';
import { chargeLabel } from '@/engine/core/power';
import { refreshBlank } from '@/engine/core/system-prefs';
import { usbCharging, usbDacActive, usbLiveRole, usbPowered } from '@/engine/core/usb';
import { icon } from '@/engine/data/icons';
import { prefRoutes } from '@/engine/data/options';
import { displayClock4 } from '@/engine/data/timezones';
import { openLayer } from '@/engine/overlays/layer';
import { screenScale } from '@/engine/stage/index';
import { cfg, current, scene, state, view } from '@/engine/state/store';
import { addActions, chip4 } from '@/engine/ui/extensions';
import { trail } from '@/engine/ui/guide';
import { cmd } from '@/engine/ui/kit';
import { paint, renderStatus, routes } from '@/engine/ui/render';
import { topbar } from '@/engine/ui/screen-chrome';

// These are prototype estimates. No host battery, application or activity data
// is read. Use eight calendar days in the player's clock, including today.
export const energyKinds=['音乐播放','听书','屏幕显示','连接与待机','USB 解码'];
export const energyGlyphs=['musicSolid','books','sun','bluetooth','usbPro'];
export const emptyTotals=()=>Array(energyKinds.length).fill(0);
export const hourBucket=level=>({level,charging:false,chargeSec:0,used:0,screen:0,darkPlay:0,minutes:emptyTotals(),cost:emptyTotals()});
export const energyDateKey=d=>[d.getFullYear(),pad(d.getMonth()+1),pad(d.getDate())].join('-');
export const sumUsage=(hours,key='used')=>hours.reduce((n,h)=>n+(h?.[key]||0),0);
export const dayDates=date=>Array.from({length:8},(_,i)=>new Date(date.getFullYear(),date.getMonth(),date.getDate()-7+i,12));
export const powerLabel=value=>Math.round(value)+'%';
export const energyNow=()=>displayClock4();
export const dataKey='batteryHistory.v1';
export const energyDevice={days:[],stamp:'',at:performance.now(),saved:0,minute:-1,loaded:false,lastCharge:false};
export const energyLevel=()=>constrain(Number(cfg.battery4)||0,0,100);
export function sampleDay(date,index,now){
 // The older rows are examples, not device measurements. Previous days include
 // a morning top-up and, on two days, a short evening charge.
 const today=index===7,n=today?now.getHours():24,levels=Array(24).fill(null);
 const rates=[.35,.15,.09,.1,.09,.15,1.2,4.6,6.2,4,3.1,2.6,4.8,2.6,3,3.8,4.1,5.5,5.9,3.3,4.1,5.3,3.5,2];
 const target=today?Math.max(0,100-energyLevel()):[61,78,53,88,67,83,72][index];
 const peak=today?Math.min(4,Math.max(0,n-3)):3+(index%3);
 const lastTopUp=!today&&(index===1||index===5);
 const factors=rates.map((r,i)=>i>=peak&&i<n&&(!lastTopUp||i!==17)?r*(1+.22*Math.sin(7*index+1.5*i)):0);
 const scale=target/Math.max(.001,factors.reduce((a,b)=>a+b,0));
 let level=peak?35+(index%4)*8:100;
 const raise=(100-level)/Math.max(1,peak);
 for(let i=0;i<n;i++){
   const cell=hourBucket(level),cost=factors[i]*scale;
   if(i<peak||lastTopUp&&i===17){
     cell.charging=true;cell.chargeSec=i<peak?3240:2460;
     level=Math.min(100,level+(i<peak?raise:24))
   }else level=Math.max(0,level-cost);
   cell.level=level;cell.used=cost;
   const sc=Math.min(38,Math.round(cost*(2.2+(i%3)*.5)));
   const audio=Math.min(59,Math.round(cost*7.8)),book=i===7||i===18;
   cell.screen=sc*60;cell.darkPlay=Math.min(60-sc,Math.round(audio*.84))*60;
   cell.minutes=[book?0:audio,book?audio:0,sc,Math.max(0,60-audio-sc),0];
   cell.cost=[book?0:cost*.59,book?cost*.59:0,cost*.28,cost*.13,0];levels[i]=cell
 }
 if(today)levels[n]=hourBucket(energyLevel());
 return {key:energyDateKey(date),hours:levels}
}
export function validDay(d){
 const valid=n=>Number.isFinite(n)&&n>=0&&n<=1e5;
 return d&&/^\d{4}-\d\d-\d\d$/.test(d.key)&&Array.isArray(d.hours)&&d.hours.length===24&&d.hours.every(
  h=>h===null||h&&valid(h.level)&&h.level<=100&&typeof h.charging==='boolean'&&['used','screen','darkPlay','chargeSec'].every(k=>valid(h[k]))&&['cost','minutes'].every(k=>Array.isArray(h[k])&&h[k].length===energyKinds.length&&h[k].every(valid)))
}
export function prepareHistory(now){
 const desk=energyDevice,stamp=energyDateKey(now);
 if(desk.stamp===stamp)return;
 if(!desk.loaded){
  const old=recall(dataKey,null);
  if(old&&Array.isArray(old.days)&&old.days.length<=8&&old.days.every(validDay)&&Number.isFinite(old.level)&&old.level<=100&&old.level>=0){
    desk.days=old.days;cfg.battery4=old.level
  }
  desk.loaded=true
 }
 const first=!desk.days.length;
 desk.days=dayDates(now).map((d,i)=>desk.days.find(a=>a.key===energyDateKey(d))||
   (first?sampleDay(d,i,now):{key:energyDateKey(d),hours:Array(24).fill(null)}));
 desk.stamp=stamp;
 if(view()==='batteryUsage'){scene().day=7;scene().period=null}
}
export function saveEnergy(){
 const model=energyDevice;
 if(model.loaded){keep(dataKey,{days:model.days,level:energyLevel()});model.saved=performance.now()}
}
export function addEnergy(h,seconds){
 const dt=seconds/3600,dac=usbDacActive()&&state.usbRate&&!state.shutdown,lit=!state.off&&!state.shutdown;
 const playing=!state.shutdown&&state.playing,book=playing&&isSpoken(current());
 const connected=usbPowered(),charging=usbCharging();
 const playingNow=!!(dac||playing);
 const active=[playing&&!book,book,lit,!state.shutdown&&!playingNow&&!lit,dac];
 // Illustrative percentage points per hour. Scaled only for the preview.
 const draw=[playing&&!book?4.7:0,book?4.1:0,lit?1.45+2.6*cfg.bright/100:0,
    state.shutdown?0:.21+(cfg.bt ? .35 : 0)+(cfg.net ? .42 : 0)+(usbLiveRole()===2 ? .9 : 0),0];
 let total=0;
 for(let i=0;i<draw.length;i++){
  if(active[i])h.minutes[i]+=seconds/60;
  const cost=connected?0:dt*draw[i];h.cost[i]+=cost;total+=cost
 }
 h.used+=total;
 if(lit)h.screen+=seconds;
 if(!lit&&playingNow)h.darkPlay+=seconds;
 if(charging){h.charging=true;h.chargeSec+=seconds}
 h.level=cfg.battery4=constrain(energyLevel()+dt*(charging?34:0)-total,0,100)
}
export function energyTick(ms=performance.now(),date=energyNow()){
 const model=energyDevice;
 prepareHistory(date);
 const i=date.getHours(),hours=model.days[7].hours;
 const h=hours[i]??=hourBucket(energyLevel()),old=chargeLabel(),was=usbCharging();
 // Ignore clock jumps and browser suspension, not counted as hours of use.
 const dt=(ms-model.at)/1000;model.at=ms;
 if(dt>0&&dt<90&&(!document.hidden||state.playing||usbPowered()))addEnergy(h,dt);
 if(usbCharging())h.charging=true;
 const changed=old!==chargeLabel()||was!==usbCharging();
 if(ms-model.saved>=30000||changed||model.lastCharge!==usbCharging())saveEnergy();
 if(changed){
   renderStatus();syncLamp();refreshBlank();
   if(['battery','general4','usb'].includes(view())&&!state.overlay&&!state.off&&!state.locked&&!gesture)paint()
 }
 if((model.minute!==date.getMinutes()||model.lastCharge!==usbCharging())&&view()==='batteryUsage'&&!state.off&&!gesture)refreshEnergy();
 model.minute=date.getMinutes();model.lastCharge=usbCharging()
}

export function energyLink(){
 const ns=energyDevice.days.map(d=>sumUsage(d.hours));
 return `<button class="prefRow usageLink" data-act="batteryUsage">
 <i class="prefGlyph" style="--badge:#2783ed">${icon('usageIO',18)}</i><span>电量统计</span><span class="tinyBars" aria-hidden="true">${ns.map(n=>`<i style="height:${constrain(n,4,100)}%"></i>`).join('')}</span>${icon('right',14,2.4)}</button>`
}

export function readableDuration(mins){
 if(mins<=0)return '0 分钟';
 const m=Math.floor(mins),hours=Math.floor(m/60);
 return m?([hours?hours+' 小时':'',m%60?m%60+' 分钟':''].filter(Boolean).join(' ')):'不足 1 分钟'
}
export function legendGrid(max){
 return `<div class="energyAxis" aria-hidden="true">${[max,max/2,0].map(val=>`<i><span>${val}%</span></i>`).join('')}</div>`
}
export function usageHeading(all,which,now){
 const date=dayDates(now)[which],today=which===7;
 const before=today?now.getHours()+1:24;
 const title=(today?'今天':which===6?'昨天':'周'+'日一二三四五六'[date.getDay()])+' · '+(date.getMonth()+1)+'月'+date.getDate()+'日';
 const chosen=all[which].hours,total=sumUsage(chosen);
 const averages=all.filter((d,i)=>i!==which&&i!==7&&d.hours.some(Boolean)).map(d=>sumUsage(d.hours.slice(0,before)));
 const average=averages.reduce((a,b)=>a+b,0)/Math.max(1,averages.length);
 const delta=Math.round(total-average);
 const note=!chosen.some(Boolean)?'这一天还没有记录':!averages.length?'正在记录用量':Math.abs(delta)<3?'与平时用量接近':
  '比平时'+(today?'同期':'')+(delta<0?'少':'多')+Math.abs(delta)+' 个百分点';
 return `<div class="daySummary" aria-live="polite"><div><b>${title}</b><small>${note}</small></div><strong>${chosen.some(Boolean)?powerLabel(total):'—'}</strong></div>`
}
export function usageDays(all,which,now){
 const max=Math.max(100,Math.ceil(Math.max(...all.map(d=>sumUsage(d.hours)))/50)*50);
 const until=which===7?now.getHours()+1:24;
 const bars=dayDates(now).map((d,i)=>{
   const hours=all[i].hours,value=sumUsage(hours),part=sumUsage(hours.slice(0,until)),chosen=which===i;
   const label=(d.getMonth()+1)+'月'+d.getDate()+'日，'+(hours.some(Boolean)?'用电 '+powerLabel(value):'无记录');
   return `<button aria-label="${label}" data-act="energyDay:${i}" aria-pressed="${chosen}">
    <span><i class="allUse" style="height:${value/max*100}%"></i><i style="height:${part/max*100}%"></i></span>
    <small>${i===7?'今':'日一二三四五六'[d.getDay()]}</small></button>`
 }).join('');
 return `<div class="energyGraph dailyUse">${legendGrid(max)}<div class="energyBars" data-energy="day" role="group" aria-label="近八天耗电">${bars}</div></div>`
}
export function usageHours(hours,period){
 const buttons=Array.from({length:4},(_,i)=>{
  const slice=hours.slice(i*6,i*6+6),segment=pad(i*6)+'–'+pad((i+1)*6)+' 时';
  const cells=slice.map(h=>!h?'<span></span>':`<span class="${h.charging?'plugTime':''}"><i style="height:${h.level}%"></i></span>`).join('');
  return `<button data-act="energyPeriod:${i}" aria-label="${segment}，${slice.some(Boolean)?'耗电 '+powerLabel(sumUsage(slice)):'未记录'}" aria-pressed="${i===period}" ${!slice.some(Boolean)?'disabled':''}>
   <b>${cells}</b><small>${pad(i*6)}</small></button>`
 }).join('');
 return `<div class="hourLabel"><strong>${period==null?'电池电量':pad(period*6)+':00 – '+pad(period*6+6)+':00 · '+powerLabel(sumUsage(hours.slice(period*6,period*6+6)))}</strong>${period==null?
    `<span>${icon('powerIO',13)} 充电</span>`:`<button data-act="allHours">全天 ${icon('close',13)}</button>`}</div>
  <div class="energyGraph hourlyUse${period!=null?' filtered':''}">${legendGrid(100)}<div class="energyBars" role="group" data-energy="period" aria-label="分时电量，可选择六小时区间">${buttons}</div></div>`
}
export function usageBreakdown(rows,minutes){
 const values=energyKinds.map((name,i)=>({name,i,n:rows.reduce((n,h)=>n+(h?h[minutes?'minutes':'cost'][i]:0),0)}));
 const total=values.reduce((a,b)=>a+b.n,0);
 const list=values.filter(r=>r.n>0).sort((a,b)=>b.n-a.n).map(({i,name,n})=>{
   const share=n/total*100;
   const label=minutes?readableDuration(n):share<1?'不足 1%':powerLabel(share);
   return `<div class="energyRow">${chip4(energyGlyphs[i],[2,3,0,6,4][i])}<span>${name}<i style="--share:${share}%"></i></span><b>${label}</b></div>`
 }).join('');
 return `<div class="energyDetailTitle"><h3>播放与系统</h3><button data-act="energyMetric">${minutes?'查看占比':'查看时长'}${icon('rotate',14)}</button></div>
 <section class="pGroup breakdown">${list||`<p>${minutes?'暂无活动记录':'这个时段未消耗电池电量'}</p>`}</section>
 <p class="energyNote">${minutes?'屏幕和播放可同时使用，时长会重叠。':'占比按所选时段的总耗电计算。'}绿色标记表示充电，外部供电不计入耗电。用量为网页模拟。</p>`
}
export function renderEnergy(){
 const now=energyNow();prepareHistory(now);
 const s=scene(),i=s.day??7,period=s.period??null,all=energyDevice.days,hours=all[i].hours;
 const rows=period==null?hours:hours.slice(6*period,6*period+6);
 return `<section class="pGroup energySheet">
    ${usageHeading(all,i,now)}${usageDays(all,i,now)}
    ${usageHours(hours,period)}
    <div class="energyTimes"><div><small>亮屏使用</small><b>${readableDuration(sumUsage(rows,'screen')/60)}</b></div>
    <div><small>熄屏播放</small><b>${readableDuration(sumUsage(rows,'darkPlay')/60)}</b></div></div>
   </section>
   ${usageBreakdown(rows,!!s.unitMinutes)}`
}
export function refreshEnergy(){
 const node=$('.page:last-child .energyContent',pages);
 if(!node||view()!=='batteryUsage')return;
 const prev=document.activeElement;
 const focus=node.contains(prev)?prev.dataset.act:null;
 node.innerHTML=renderEnergy();
 if(focus)$$('button',node).find(el=>el.dataset.act===focus)?.focus({preventScroll:true})
}

export function selectPeriod(n,toggle){
 const s=scene();
 if(n!=null&&!energyDevice.days[s.day??7].hours.slice(6*n,6*n+6).some(Boolean))return;
 s.period=toggle&&s.period===n?null:n;refreshEnergy()
}
export function selectDay(n){
 if(!Number.isInteger(n)||n<0||n>7)return;
 scene().day=n;scene().period=null;refreshEnergy()
}

on('ready',()=>{prepareHistory(energyNow());energyDevice.at=performance.now();renderStatus();syncLamp()});
window.addEventListener('pagehide',saveEnergy);
document.addEventListener('visibilitychange',()=>{energyDevice.at=performance.now();if(document.hidden)saveEnergy()});
prefRoutes.push('batteryUsage');
trail.batteryUsage=['settings','general4','battery'];
routes.batteryUsage=()=>topbar('电量统计',cmd('energyHelp','如何统计耗电','info',21))+
 `<div class="scroll pList energyScroll" data-touch="scroll"><div class="energyTag"><h3>每日用量</h3><span>近 8 天 · 模拟</span></div><div class="energyContent">${renderEnergy()}</div></div>`;
addActions({
 energyDay:n=>selectDay(+n),energyPeriod:n=>selectPeriod(+n,true),allHours:()=>selectPeriod(null),
 energyMetric:()=>{scene().unitMinutes=!scene().unitMinutes;refreshEnergy()},
 energyHelp:()=>openLayer('proHelp',{title:'电量统计',body:[
  '点按或滑动上图切换日期。灰柱表示用量，选今天时，浅灰部分是往日稍晚的用量。百分比指消耗量。',
  '下图显示剩余电量。点选时段可查看明细，再点恢复全天。绿色表示充电。','历史是示例数据。网页按播放、亮屏和供电状态估算变化，未读取设备电池。'
 ]})
});
on('gesture',(g,dx,dy,horizontal)=>{
 if(!horizontal||view()!=='batteryUsage'||g.x<23)return;
 const bars=g.button?.closest('[data-energy]');if(!bars)return;
 const rect=bars.getBoundingClientRect(),bound=screen.getBoundingClientRect();
 g.energyAxis=bars.dataset.energy;g.energyStart=(rect.left-bound.left)/screenScale;
 g.energyWidth=rect.width/screenScale;g.energyLast=-1;
 return true
});
on('gestureMove',(g,dx)=>{
 if(!g.energyAxis||view()!=='batteryUsage')return;
 const days=g.energyAxis==='day',count=days?8:4;
 const n=constrain(Math.floor((g.x+dx-g.energyStart)*count/g.energyWidth),0,count-1);
 if(n!==g.energyLast){g.energyLast=n;if(days)selectDay(n);else selectPeriod(n,false)}
});

