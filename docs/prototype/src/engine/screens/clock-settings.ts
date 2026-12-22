/**
 * screens/clock-settings.ts
 * 由 legacy/index.html 拆分：原行 7323-7370
 */
import { updateSound } from '@/engine/core/audio-engine';
import { $, fire, on, pad } from '@/engine/core/dom';
import { seedParam } from '@/engine/core/tone';
import { moreDefaults } from '@/engine/data/options';
import { clockSettings4, formatZone4, minutesOffset4, zoneList4 } from '@/engine/data/timezones';
import { cfg, scene, state, view } from '@/engine/state/store';
import { addActions, ask4, bottom4, button4, declare, featurePage, hint4, persist4, register } from '@/engine/ui/extensions';
import { toast } from '@/engine/ui/kit';
import { back, navigate, openDirect } from '@/engine/ui/nav';
import { paint, routes } from '@/engine/ui/render';
import { musicClock } from '@/engine/ui/screen-chrome';
import { savePrefs } from '@/engine/core/save';

export const timeLabels4=['年','月','日','时','分','秒'];
export function clockEdit4(){
 const {parts,clockMode,idx}=scene(),offset=clockMode?3:0;
 const card=clockMode?`<section class="clockDraft4" style="--clockH:${parts[3]*30+parts[4]*.5}deg;--clockM:${parts[4]*6}deg;--clockS:${parts[5]*6}deg">${musicClock()}</section>`:`<div class="draftDate4"><span>${parts[0]} 年 ${parts[1]} 月</span><strong>${parts[2]}</strong></div>`;
 return featurePage(clockMode?'设置时间':'设置日期',card+`<section class="dateGrid4">${[offset,offset+1,offset+2].map(i=>`<button data-act="focusDate4:${i}" aria-pressed="${idx===i}">${pad(parts[i])}<small>${timeLabels4[i]}</small></button>`).join('')}</section><div class="twin4">${button4('incDate4:-1','−  1')}${button4('incDate4:1','＋  1')}</div>`+hint4('侧键切换字段，音量键调整数值。'),'','',bottom4('setDate4','确定','tick'))
}
export function changeClockPart4(direction){
 const {parts:p,idx:i}=scene(),lo=i===0?1970:i<3?1:0,high=[2099,12,new Date(p[0],p[1],0).getDate(),23,59,59][i];
 p[i]+=direction;if(p[i]>high)p[i]=lo;if(p[i]<lo)p[i]=high;
 p[2]=Math.min(p[2],new Date(p[0],p[1],0).getDate());paint()
}
export function setClock4(){
 const [y,m,d,h,i,s]=scene().parts;
 const target=Date.UTC(y,m-1,d,h,i,s);
 let utc=target;
 for(let j=0;j<3;j++)utc=target-minutesOffset4(cfg.zone4,utc)*60000;
 if(formatZone4(cfg.zone4,utc).join()!==scene().parts.join())return toast('此时间因夏令时不可用');
 cfg.offset4=utc-Date.now();savePrefs();back();toast('已调整原型时间')
}

export function resetPref4(){
 ask4('还原播放器设置？','重置声音、外观、按键、USB 与电源设置。保留本地曲目、歌单、收藏和主屏布局。','还原',()=>{
  const savedContent=Object.fromEntries(['marks','longPositions','entityRatings','listenTotal','listenBySong','listenDays','localModes'].map(k=>[k,cfg[k]]));
  Object.assign(cfg,moreDefaults,savedContent,{
    vol:35,limit:85,matchLevel4:0,swap4:false,eqOn:false,peqOn:false,peq:seedParam(),preamp:0,gains:[0,0,0,0,0],mono:false,guard:true,outputEq:{},outputLevels:{},output:'3.5 mm',wiredOut:'3.5 mm',
    layout:0,autoLight4:false,rimSense4:50,accent:0,light:false,paper:0,glass:0,cal:1,random:false,loop:1,speed:1,twelve:false,zone4:'Asia/Shanghai',offset4:0,shutdown4:0,standby4:false,
    bt:false,wifi:'',net:false,linked:'',screenTime:0
  });
  state.sleepAt=0;state.sleepEnd=false;fire('reset4');savePrefs();updateSound();openDirect('home');toast('已还原设置')
 })
}

on('key',a=>{
 if(view()!=='clockEdit4'||state.locked||state.off||state.overlay)return;
 const s=scene();
 if(['next','prev'].includes(a)){const b=s.clockMode?3:0;s.idx=b+(s.idx-b+(a==='next'?1:2))%3;paint();return true}
 if(a.startsWith('vol')){changeClockPart4(a==='volup'?1:-1);return true}
 if(a==='play'){setClock4();return true}
});
addActions({
 setZone4:i=>{cfg.zone4=scene().zones[i][0];savePrefs();back()},
 editTime4:i=>navigate('clockEdit4',{clockMode:+i,idx:+i*3,parts:formatZone4(cfg.zone4,Date.now()+cfg.offset4)}),
 focusDate4:i=>{scene().idx=+i;paint()},incDate4:v=>changeClockPart4(+v),setDate4:setClock4,syncTime4:()=>{cfg.offset4=0;persist4('已同步')}
});
declare('clockZones','日期与时区',['clock'],'连接与系统','按当前时差选择城市，调整原型日期、时间与时制。','clock',clockSettings4);
Object.assign(routes,{zonesPage4:zoneList4,clockEdit4});
register('resetPref4',resetPref4);

