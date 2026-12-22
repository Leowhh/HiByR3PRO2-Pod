/**
 * data/timezones.ts
 * 由 legacy/index.html 拆分：原行 7277-7322
 */
import { pad, shortTime } from '@/engine/core/dom';
import { icon } from '@/engine/data/icons';
import { dateLabel } from '@/engine/screens/clock';
import { cfg, scene } from '@/engine/state/store';
import { button4, chip4, extendConfig, featurePage, hero4, hint4, line4, mark4, toggle4 } from '@/engine/ui/extensions';
import { category } from '@/engine/ui/prefs';

export const zones4=[
 ['Etc/GMT+12','国际日期变更线'],['Pacific/Pago_Pago','帕果帕果'],['Pacific/Honolulu','檀香山'],['America/Anchorage','安克雷奇'],
 ['America/Los_Angeles','洛杉矶'],['America/Phoenix','凤凰城'],['America/Denver','丹佛'],['America/Chicago','芝加哥'],['America/Mexico_City','墨西哥城'],
 ['America/New_York','纽约'],['America/Halifax','哈利法克斯'],['America/St_Johns','圣约翰斯'],['America/Sao_Paulo','圣保罗'],['America/Noronha','诺罗尼亚'],
 ['Atlantic/Azores','亚速尔群岛'],['UTC','协调世界时'],['Europe/London','伦敦'],['Europe/Paris','巴黎'],['Europe/Berlin','柏林'],
 ['Africa/Cairo','开罗'],['Europe/Athens','雅典'],['Europe/Moscow','莫斯科'],['Asia/Tehran','德黑兰'],['Asia/Dubai','迪拜'],['Asia/Kabul','喀布尔'],
 ['Asia/Almaty','阿拉木图'],['Asia/Kolkata','加尔各答'],['Asia/Kathmandu','加德满都'],['Asia/Dhaka','达卡'],['Asia/Yangon','仰光'],['Asia/Bangkok','曼谷'],
 ['Asia/Shanghai','上海'],['Asia/Hong_Kong','香港'],['Asia/Taipei','台北'],['Asia/Singapore','新加坡'],['Australia/Eucla','尤克拉'],
 ['Asia/Tokyo','东京'],['Asia/Seoul','首尔'],['Australia/Adelaide','阿德莱德'],['Australia/Brisbane','布里斯班'],['Australia/Sydney','悉尼'],
 ['Australia/Lord_Howe','豪勋爵岛'],['Pacific/Noumea','努美阿'],['Pacific/Fiji','斐济'],['Pacific/Auckland','奥克兰'],['Pacific/Chatham','查塔姆群岛'],
 ['Pacific/Apia','阿皮亚'],['Pacific/Kiritimati','基里蒂马蒂']
];

export const timeFmt4=new Map();
export function city4(zone){return zones4.find(x=>x[0]===zone)?.[1]||zone}
export function formatZone4(zone,stamp){
 if(!timeFmt4.has(zone))timeFmt4.set(zone,new Intl.DateTimeFormat('en-US',{timeZone:zone,hourCycle:'h23',year:'numeric',month:'numeric',day:'numeric',hour:'numeric',minute:'numeric',second:'numeric'}));
 const d=Object.fromEntries(timeFmt4.get(zone).formatToParts(stamp).map(x=>[x.type,+x.value]));
 return [d.year,d.month,d.day,d.hour%24,d.minute,d.second]
}
export function minutesOffset4(zone,stamp){
 const [y,m,d,h,j,s]=formatZone4(zone,stamp);
 return Math.round((Date.UTC(y,m-1,d,h,j,s)-stamp)/60000)
}
export function displayClock4(){
 const [y,m,d,h,j,s]=formatZone4(cfg.zone4,Date.now()+cfg.offset4);
 return new Date(y,m-1,d,h,j,s)
}
export function zoneLabel4(min){
 const abs=Math.abs(min);return 'GMT'+(min<0?'−':'+')+Math.floor(abs/60)+(abs%60?':'+pad(abs%60):'')
}
export function cityRows4(){
 const now=Date.now()+cfg.offset4,items=[];
 for(const [key,label] of zones4)try{items.push([key,label,minutesOffset4(key,now)])}catch{}
 return items.sort((a,b)=>a[2]-b[2])
}
export function clockSettings4(){
 return featurePage('日期与时间',hero4(shortTime(displayClock4()),dateLabel()+' · '+city4(cfg.zone4))+
 category('',toggle4('hourmode','12 小时制',cfg.twelve)+line4('zonesPage4','时区',city4(cfg.zone4),'',mark4(zoneLabel4(minutesOffset4(cfg.zone4,Date.now()+cfg.offset4))))+
  line4('editTime4:0','设置日期','',chip4('day',0))+line4('editTime4:1','设置时间','',chip4('clock',3)))+
 button4('syncTime4','同步电脑时间','loop4')+hint4('只调整显示时间。r140 用 RTC 开机校时，手动调整保存在应用内，不写回硬件时钟。'))
}
export function zoneList4(){
 const s=scene(),items=cityRows4();s.zones=items;
 return featurePage('时区',category('按当前时差排序',items.map(([key,label,d],i)=>line4('setZone4:'+i,label,'',`<small class="tz4">${zoneLabel4(d)}</small>`,cfg.zone4===key?icon('tick',19):'<i></i>')).join('')))
}

extendConfig({zone4:'Asia/Shanghai',offset4:0});

