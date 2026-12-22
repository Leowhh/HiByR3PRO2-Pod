/**
 * screens/clock.ts
 * 由 legacy/index.html 拆分：原行 3915-3944
 */
import { $, $$, mmss, pad, screen } from '@/engine/core/dom';
import { usbPowered } from '@/engine/core/usb';
import { options } from '@/engine/data/options';
import { city4, displayClock4 } from '@/engine/data/timezones';
import { cfg, state } from '@/engine/state/store';
import { tabs4 } from '@/engine/ui/extensions';
import { cmd } from '@/engine/ui/kit';
import { listAction } from '@/engine/ui/rows';
import { musicClock, topbar } from '@/engine/ui/screen-chrome';

export function dateLabel(){
  const d=displayClock4();return (d.getMonth()+1)+' 月 '+d.getDate()+' 日  星期'+'日一二三四五六'[d.getDay()]
}
export function pageClock(){
  return `${topbar('时钟',cmd('hourmode','切换十二或二十四小时','settings',21))}
    <button class="timeface" data-act="face">${cfg.clockFace?'<strong data-currentTime></strong>':musicClock()}<span>${dateLabel()}</span></button>
    ${listAction('sleep','睡眠定时','moon',sleepLabel())}${listAction('clockZones','日期与时间','settings',city4(cfg.zone4))}`
}
export function sleepLabel(){return state.sleepEnd?'本曲结束':state.sleepAt?mmss(Math.max(0,Math.ceil((state.sleepAt-Date.now())/1000))):'关闭'}
export function pageSleep(){
  const set=state.sleepEnd||state.sleepAt;
  const wheel=(id,max)=>`<div class="snap" data-touch="wheel" data-wheel="${id}" role="spinbutton" tabindex="0" aria-label="${id==='h'?'小时':'分钟'}" aria-valuemin="0" aria-valuemax="${max-1}">${Array.from({length:max},(_,i)=>`<button tabindex="-1" data-act="wheel:${id},${i}">${pad(i)}</button>`).join('')}</div>`;
  return `${topbar('睡眠定时')}
   <div class="sleepMode">${tabs4('sleepAction',options.sleepAction,cfg.sleepAction)}</div>
   <div class="sleepText">${set?'剩余时间 <b data-sleep></b>':cfg.sleepAction?(usbPowered()?'到时进入充电界面':'到时自动关机，仅这一次'):'到时暂停播放并熄屏'}</div>
   <div class="timePicker">${wheel('h',13)}<span>时</span>${wheel('m',60)}<span>分</span></div>
   <div class="sleepActions"><button data-act="sleepEnd">${cfg.sleepAction?'本曲结束时关机':'本曲结束时停止'}</button><button class="primary" data-act="${set?'stopSleep':'startSleep'}">${set?'取消定时':'开始计时'}</button></div>`
}
export function bindTimer(n){
  $$('.snap',n).forEach((p,i)=>{
    const v=i?state.sleepMin%60:Math.floor(state.sleepMin/60);
    p.scrollTop=v*46;p.setAttribute('aria-valuenow',v);p.children[v].classList.add('on');
    p.addEventListener('scroll',()=>{
      const sel=Math.round(p.scrollTop/46);
      $('.on',p)?.classList.remove('on');p.children[sel]?.classList.add('on');
      p.setAttribute('aria-valuenow',sel)
    })
  })
}
export function timerValue(){return $$('.page:last-child .snap',screen).reduce((a,w,i)=>a+Math.round(w.scrollTop/46)*(i?1:60),0)}
