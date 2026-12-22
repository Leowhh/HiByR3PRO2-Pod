/**
 * core/strip.ts
 * 由 legacy/index.html 拆分：原行 9268-9311
 */
import { on, pad, screen, shortTime, statusBar } from '@/engine/core/dom';
import { accents } from '@/engine/core/prefs-model';
import { usbLiveRole } from '@/engine/core/usb';
import { icon } from '@/engine/data/icons';
import { displayClock4 } from '@/engine/data/timezones';
import { cfg, state } from '@/engine/state/store';
import { extendConfig, persist4, popup4, register } from '@/engine/ui/extensions';
import { syncView } from '@/engine/ui/render';
import { statusCell } from '@/engine/core/system-prefs';

// Brightness, light mode and accent are shared by all pages.

export const stripState4={at:0,transport:''};
// The player always has a placeholder track, even on a fresh boot. Only an
// actual pause can leave the pause mark. Natural endings return to idle.
export const stripTransport=()=>state.shutdown?'':state.playing?'play':state.pausedTrack&&state.pausedTrack===state.cur?'pause':'';
export function family4(){return 'r3'}
export function renderStrip4(){
 const t=displayClock4();
 const h=t.getHours(),clock=cfg.twelve?String(h%12||12)+':'+pad(t.getMinutes())+(h>=12?' PM':' AM'):shortTime(t);
 const mark=stripState4.transport=stripTransport();
 const label=mark==='play'?'正在播放':mark==='pause'?'已暂停':'';
 const signal=mark?`<span class="transportSignal" data-state="${mark}" role="img" aria-label="${label}">${icon(mark,13)}</span>`:'';
 const markup=`<span class="leftInfo"><b class="stripText4 oneLine">${clock}</b>${signal}${state.sleepAt||state.sleepEnd?icon('moon',13,2):''}</span>
 <span class="icons"><span class="conn">${state.usbPeer&&usbLiveRole()?icon(`usbPro`,14):``}${cfg.net&&cfg.wifi?icon('wifi',16):''}${cfg.bt?icon('bluetooth',16):''}${icon(cfg.vol?(cfg.bt&&cfg.linked?'phones':'speaker'):'mute',15,2)}${cfg.vol}</span><span class="conn powerCell cell0">${statusCell()}</span></span>`;
 if(stripState4.html!==markup){statusBar.innerHTML=markup;statusBar.setAttribute('aria-label',(label?label+'，':'')+'打开快捷控制');stripState4.html=markup}
}
export function snapshotLook4(){
 const {paper,glass,light,accent,autoLight4}=cfg;return {paper,glass,light,accent,autoLight4}
}
export function autoLook4(){
 if(!cfg.autoLight4)return;
 const h=displayClock4().getHours();cfg.light=h>=7&&h<19
}

extendConfig({autoLight4:false,round4:true});
register('lightPicker4',()=>popup4('深浅模式',[
 ['switchLight4:dark','深色','moon',!cfg.autoLight4&&!cfg.light],
 ['switchLight4:light','浅色','sun',!cfg.autoLight4&&cfg.light],
 ['switchLight4:auto','自动 · 07:00 至 19:00 浅色','clock',cfg.autoLight4]
]));
register('switchLight4',kind=>{
 cfg.autoLight4=kind==='auto';if(!cfg.autoLight4)cfg.light=kind==='light';
 autoLook4();persist4()
});
on('sync',()=>{
 screen.dataset.skin4='r3';screen.dataset.round4='true';
 screen.style.setProperty('--sel4',accents[cfg.accent]?.[2]||'#155cca')
});
on('tick',()=>{
 if(!cfg.autoLight4||Date.now()-stripState4.at<2000)return;
 stripState4.at=Date.now();const old=cfg.light;autoLook4();
 if(old!==cfg.light)syncView()
});

