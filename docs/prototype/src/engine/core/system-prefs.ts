/**
 * core/system-prefs.ts
 * 由 legacy/index.html 拆分：原行 11416-11531
 */
import { onHardware, power } from '@/engine/core/actions';
import { constrain, el, on, screen } from '@/engine/core/dom';
import { energyLink } from '@/engine/core/energy';
import { leaf } from '@/engine/core/files';
import { toggle } from '@/engine/core/playback';
import { chargeLabel } from '@/engine/core/power';
import { hasRemoteJack } from '@/engine/core/pro-settings';
import { usbChargeText, usbCharging, usbLiveRole, usbPowered, usbRoles } from '@/engine/core/usb';
import { icon } from '@/engine/data/icons';
import { acc, options, prefHooks, prefRoutes } from '@/engine/data/options';
import { showWakeButton } from '@/engine/device/aux-pages';
import { wheel4 } from '@/engine/device/remote';
import { openLayer } from '@/engine/overlays/layer';
import { tray } from '@/engine/overlays/quick';
import { sleepLabel, timerValue } from '@/engine/screens/clock';
import { bare, screenScale } from '@/engine/stage/index';
import { cfg, state } from '@/engine/state/store';
import { addActions, extendConfig, panels4, persist4 } from '@/engine/ui/extensions';
import { entries, trail } from '@/engine/ui/guide';
import { toast } from '@/engine/ui/kit';
import { remember } from '@/engine/ui/nav';
import { preferencesPage } from '@/engine/ui/prefs';
import { paint, routes } from '@/engine/ui/render';
import { savePoint } from '@/engine/core/save';

// Daily device preferences. Keep the six top-level categories, expose subpages
// through search and the on-screen settings list, and share one set of controls.

export const systemDefaults=()=>({
 percentVisible:cfg.statusBattery!==1,wakeDouble:false,remoteKeys:true,
 textSize:0,cornerQuick:false,saverMode:0,sleepAction:1,quickKeys:['bt','net','voice','eq','sleep']
});

export function statusCell(){
 const pct=constrain(Math.round(cfg.battery4),0,100),charging=usbCharging(),digits=cfg.percentVisible;
 const low=!charging&&pct<=15;
 const color=charging?'#34d568':low?'#ee293e':'currentColor';
 const shell='<rect x=".45" y=".5" width="25" height="14" rx="4.35"/>';
 const fill=digits?`<g fill="${color}"><g fill="${low?'#ae122c':color}" opacity="${low?1:.64}">${shell}</g><g style="clip-path:inset(0 ${28.6-.45-25*pct/100}px 0 0)">${shell}</g></g>`:
  `<rect x=".92" y="1" width="24" height="13" rx="3.95" stroke="currentColor" stroke-opacity=".58" stroke-width="1.25" fill="none"/><rect x="2.59" y="2.7" width="${20.66*pct/100}" height="9.6" rx="2.28" fill="${color}"/>`;
 const text=digits?`<text x="12.82" y="11.56" text-anchor="middle" fill="${charging?'#051c0e':low?'#fff':'var(--cell-ink,var(--inv))'}" font-size="${pct===100?10.5:11.7}" font-weight="750" letter-spacing="-.34">${pct}</text>`:'';
 const bolt=charging?`<path fill="${digits?'#32d566':'#102c1a'}" ${digits?'transform="translate(22.9 0)"':'stroke="#e5fff1" stroke-width=".6"'} d="M14.6 .45 8.57 8.38H12L11.06 14.55 17.17 6.43H13.73Z"/>`:'';
 const width=digits&&charging?40:28.6;
 return `<span class="cellStatus" aria-label="电量 ${pct}%，${usbChargeText()}"><svg viewBox="0 0 ${width} 15" width="${digits?Math.round(width):25}" height="15" aria-hidden="true">${fill}<path d="M26.95 4.92C29.15 5.57 29.15 9.43 26.95 10.08Z" opacity=".58" fill="currentColor"/>${text}${bolt}</svg></span>`
}
export function batteryMonitor(){
 const pct=constrain(Math.round(cfg.battery4),0,100);
 return `<button class="batteryReadout" data-act="powerInfo" aria-label="${pct}%，${usbChargeText()}，查看电池状态"><div><b>${pct}<small>%</small></b><span>电池状态 · ${usbChargeText()} ${icon('right',14)}</span></div><div class="cellMeter" aria-hidden="true"><i style="width:${pct}%"></i></div></button>`
}
export function ledLink(){
 return `<button class="prefRow" data-act="led">${ledIcon()}<span>LED 指示灯</span><small class="lampBrief"><i class="lampBulb"></i><span data-lamp-readout="brief"></span></small>${icon('right',14,2.4)}</button>`
}
export function ledIcon(){return `<i class="prefGlyph" style="--badge:#1b96ba">${icon('lampIO',18,2)}</i>`}

export function refreshBlank(){
 const n=el('blank'),visible=state.off&&state.shutdown&&usbPowered();
 const tag=visible?[usbChargeText(),chargeLabel()].join(' '):'';
 if(n.dataset.charging===tag)return;
 n.dataset.charging=tag;
 n.innerHTML=visible?`<section class="usbOff"><i>${icon('powerIO',33)}</i><strong>${chargeLabel()}</strong><span>${usbChargeText()} ${icon('right',14)}</span><small>按电源键开机</small></section>`:''
}
export function reachSleepEnd(){
 const shut=cfg.sleepAction===1;
 state.sleepAt=0;state.sleepEnd=false;state.restartMusic=false;
 if(state.playing)toggle();
 remember();state.off=true;state.locked=true;state.shutdown=shut;
 if(shut)state.usbRate=0;
 savePoint();paint()
}
export let wakeTap=null;
export function tapBlank(e){
 if(!state.off||!cfg.wakeDouble||state.shutdown){
   wakeTap=null;if((bare()||wheel4.embedded)&&state.off&&!state.shutdown)showWakeButton();return
 }
 const now=performance.now();
 if(wakeTap&&now-wakeTap.at<=365&&Math.hypot(e.clientX-wakeTap.x,e.clientY-wakeTap.y)<=48*screenScale){
   wakeTap=null;power()
 }else wakeTap={x:e.clientX,y:e.clientY,at:now}
}

export function remoteAllowed(){
 if(!cfg.remoteKeys){toast('耳机线控已关闭');return false}
 if(!hasRemoteJack()){toast('请先切到 3.5 mm 耳机输出');return false}
 return !state.shutdown
}

for(const [id,parent] of Object.entries({usb:'general4',led:'general4',battery:'general4',quickPrefs:'display',saver:'display'})){
 prefRoutes.push(id);routes[id]=()=>preferencesPage(id);trail[id]=['settings',parent]
}
extendConfig(systemDefaults());
Object.assign(options,{textSize:['标准','大号'],saverMode:['关闭','专辑封面','动态封面'],sleepAction:['暂停并熄屏','关机']});
for(const [k,v] of Object.entries(systemDefaults())){
 if(typeof cfg[k]!==typeof v||options[k]&&(!Number.isInteger(cfg[k])||!options[k][cfg[k]]))cfg[k]=v
}
on('reset4',()=>Object.assign(cfg,systemDefaults(),{percentVisible:true}));
prefHooks.push((t,{f,block,leaf,flag,choice})=>{
 t.general4=leaf('通用',[
  block('',[
    f('usb','USB 工作模式','usbPro',4,usbRoles[cfg.usbRole],'USB-C Type-C OTG 设备模式 自动识别 USB DAC U 盘 文件传输 反馈 feedback'+(cfg.usbRole===2||usbLiveRole()===2?' feedback 充电 USB 存储':'')),
    {...f('led','LED 指示灯','lampIO',7,'','电源键 灯光 灯色 采样率 夜间 呼吸灯 MQA MQB'),custom:ledLink}
  ]),
  block('',[
    f('battery','电池与关机','battery',1,chargeLabel(),'电源 睡眠定时'),
    f('clockZones','日期与时间','clock',3,'','时钟 校时 时区')
  ]),
  block('',[f('about','关于本机','info',6,'R3 Pro II','存储 容量 型号 版本 DAC 芯片 解码 CS43198 CPU 处理器 主控 君正 Ingenic X1600E 分辨率 PPI'),f('resetPref4','还原设置','rewind',6,'','恢复出厂 重置')])
 ]);
 t.battery=leaf('电池与关机',[
   block('',[{...f('powerInfo','电池状态','battery',1,'','充电电流 电压 保护 USB 供电 待机'),custom:batteryMonitor},
     {...f('batteryUsage','电量统计','timingPro',0,'','电池用量 使用情况 亮屏 熄屏播放 耗电 充电记录'),custom:energyLink},
     flag('percentVisible','电量百分比','电池 状态栏 锁屏 百分号')]),
   block('',[{...choice('offTimeout','省电关机','暂停后自动关机 空闲 待机'),glyph:'powerIO',tone:acc[1]},
     {...f('sleep','睡眠定时','moon',4,sleepLabel(),'定时关机 睡眠关机'),skipSearch:true}
   ],'暂停且未连接 USB 时，连续无操作才会省电关机。睡眠定时只执行一次。')
 ]);
 const ctrl=t.controls.blocks;
 ctrl.splice(1,0,block('耳机',[flag('remoteKeys','耳机线控','3.5 mm 有线 按键 线控'),
    {...f('testRemote','测试线控','remoteIO',6,hasRemoteJack()?'3.5 mm':'仅 3.5'),skipSearch:true}
 ],'耳机误触发播放或切歌时，可关闭线控。'));
 t.display.blocks[1].rows.splice(1,0,choice('textSize','文字大小','字体大小 字号 大号字'));
 const appearance=t.display.blocks[0].rows;
 const lock=appearance.pop();
 t.display.blocks.splice(1,0,block('',[
    f('quickPrefs','控制中心','panelPro',0,'','快捷菜单 快捷操作 快捷按键 编辑 下拉'),
    lock,f('saver','屏保','photo',7,options.saverMode[cfg.saverMode],'动态封面 专辑封面 屏幕保护')
 ]));
 t.lockPrefs.blocks.push(block('',[flag('wakeDouble','双击唤醒','双击亮屏 熄屏 屏幕唤醒')],'开启后，熄屏时双击唤醒。关闭后请按电源键。熄屏不会挂起整机。'));
});
on('sync',()=>{
 screen.classList.toggle('largeIO',cfg.textSize===1);
 if(!state.off)wakeTap=null;
 refreshBlank()
});
panels4.set('remoteTest',()=>tray('模拟 3.5 mm 耳机线控',[
 ['remoteKey:prev','上一首','prev'],['remoteKey:play',state.playing?'暂停':'播放',state.playing?'pause':'play'],['remoteKey:next','下一首','next']
]));
addActions({
 testRemote:()=>{if(remoteAllowed())openLayer('remoteTest')},
 remoteKey:k=>{if(remoteAllowed()&&['prev','play','next'].includes(k))onHardware(k)},
 sleepAction:i=>{
   if(![0,1].includes(+i)||+i===cfg.sleepAction)return;
   const mins=timerValue();if(Number.isFinite(mins))state.sleepMin=mins;
   cfg.sleepAction=+i;persist4()
 }
});

