/**
 * device/aux-pages.ts
 * 由 legacy/index.html 拆分：原行 12300-12396
 */
import { power } from '@/engine/core/actions';
import { $, el, on } from '@/engine/core/dom';
import { importing } from '@/engine/core/files';
import { chargeLabel } from '@/engine/core/power';
import { scan4 } from '@/engine/core/scan';
import { partitionRows, peerName, usbActivity, usbChargeText, usbCharging, usbDacActive, usbFunction, usbPowered } from '@/engine/core/usb';
import { board, boardNote, boardRead, cardCases, chooseCard, isPlan, tfHere, tfReason, tfTitle, tfWritable } from '@/engine/device/board';
import { boardUpdating, cancelBoardSessions } from '@/engine/device/recovery';
import { sleepLabel } from '@/engine/screens/clock';
import { cfg, state } from '@/engine/state/store';
import { addActions, button4, chip4, featurePage, flag4, hint4, line4, popup4, section4, toggle4 } from '@/engine/ui/extensions';
import { entries, trail } from '@/engine/ui/guide';
import { toast } from '@/engine/ui/kit';
import { remember } from '@/engine/ui/nav';
import { category } from '@/engine/ui/prefs';
import { paint, routes } from '@/engine/ui/render';

// Auxiliary device pages share the same state as Files, USB and the stage.

export const planLink=()=>button4('planHere',isPlan()?'返回 r140 现状':'进入方案预演','rotate');

export function sleepBlock(){
 if(!isPlan())return 'r140 仅让面板和触控休眠。整机待机与 RTC 唤醒尚未接通。';
 if(state.playing)return '正在播放音乐，请先暂停';
 if(state.usbPeer)return 'USB 已连接，请先拔线';
 if(board.receive)return '请先退出蓝牙接收';
 if(board.sendUntil>Date.now())return '请先关闭无线传歌';
 if(scan4.job||importing)return '文件读取尚未结束';
 if(boardUpdating())return '版本检查尚未结束';
 if(state.shutdown)return '请先开机';
 return ''
}
export function wakeBoard(){
 clearTimeout(board.wakeTimer);board.wakeTimer=0;board.sleep=false;
 if(state.off&&!state.shutdown)power()
}
export function showWakeButton(){
 const blank=el('blank');
 if(blank.querySelector('.rWake'))return;
 const button=document.createElement('button');
 button.className='rWake';button.type='button';button.textContent='按电源键唤醒';
 button.onclick=e=>{e.stopPropagation();wakeBoard()};blank.append(button)
}
export function doStandby(){
 const reason=sleepBlock();if(reason)return toast(reason);
 board.sleep=true;remember();state.off=state.locked=true;paint();
 board.wakeTimer=setTimeout(()=>{if(board.sleep)wakeBoard()},5000)
}

Object.assign(trail,{
 storageInfo:['settings','general4','about'],screenInfo:['settings','general4','about'],
 deviceInfo:['settings','general4','about'],boardHealth:['settings','general4','about'],
 powerInfo:['settings','general4','battery'],sleepInfo:['settings','general4','battery','powerInfo'],
 dacRead:['settings','playPrefs','dac'],wirelessShare:['settings','connect']
});
routes.storageInfo=()=>{
 const card=board.card,here=tfHere(),plug=state.usbPeer==='disk';
 return featurePage('存储与保护',
  boardNote('TF 卡 · '+tfTitle(),tfReason(),tfWritable()?'storage':'lock',tfWritable()?'':'caution')+
  section4((here?line4('fileManager','浏览 TF 卡','',chip4('folder',0)):board.exported?line4('usb','查看导出状态','',chip4('usbPro',4)):'')+
   (board.exported?'':line4('cardCases','模拟更换卡片',card==='observed'?'本次核查状态':tfTitle(),chip4('storage',0)))+
   (card==='sample'||card==='protected'?toggle4('cardProtect','只读保护',card==='protected'):'')
  )+category('OTG 外部存储',(plug?partitionRows():'')+
    line4('usbStatus',plug?'查看连接状态':'连接 U 盘',plug?usbActivity():'USB-C · 未连接 U 盘',chip4('usbPro',4)))+
   hint4('模拟卡内的整理操作只在本页有效。只读卡可作为复制来源，不能写入、移动或删除。'))
};
addActions({
 cardCases:()=>popup4('模拟 TF 卡状态',Object.entries(cardCases).map(([k,[v]])=>['caseCard:'+k,v,'storage',board.card===k])),
 caseCard:chooseCard,
 cardProtect:()=>{if(board.card==='protected'||board.card==='sample')chooseCard(board.card==='protected'?'sample':'protected')}
});
routes.deviceInfo=()=>featurePage('设备信息',
 boardNote('R3 Pro II','自研播放器 1.0.0.140 · 2026-12-16','info')+
 category('版本基线',boardRead('原厂固件','HiBy 1.6')+boardRead('内核','Linux 4.4.94+')+boardRead('架构','MIPS')+
  boardRead('已加载模块','32 / 32')+boardRead('程序指纹','db8020c7…e97c814f'),
  '来自 r140 核查记录。模块加载情况与应用功能的接通状态分别统计。')+
 category('更多信息',line4('screenInfo','显示信息','480 × 720',chip4('sun',0))+
 line4('boardHealth','启动与恢复','',chip4('rewind',6))));
routes.screenInfo=()=>featurePage('显示信息',
 '<div class="rPanelDrawing" aria-hidden="true"><i></i><i></i><b>480 × 720</b><small>RGB666</small></div>'+
 category('设备面板',boardRead('面板驱动','ST7701')+boardRead('触摸','Goodix GT9xx')+
  boardRead('帧缓冲','480 × 1440 · 双页')+boardRead('像素格式','XRGB8888')+boardRead('每行','1920 字节')+boardRead('图像搬运','CPU · 未启用 DMA'))+
 category('网页预览',boardRead('布局','320 × 480')+boardRead('映射比例','1.5 倍')+
  line4('lockPrefs','双击唤醒',cfg.wakeDouble?'已开启':'已关闭',chip4('lock',4)),
  '模式名中的 62 不能代表实际帧率。55 fps 需在真机连续运动时逐帧测量，网页不作判定。'));
routes.powerInfo=()=>featurePage('电池状态',
 boardNote(chargeLabel()+' · '+usbChargeText(),usbPowered()?peerName()+'供电 · 模拟连接':'电量来自网页使用情况估算','battery',board.powerIssue?'caution':'green')+
 category('电源',line4('usbStatus','USB 连接',usbFunction(),chip4('usbPro',4))+
  boardRead('供电协商',usbPowered()?'未报告 PD':'—')+
  boardRead('充电电流',usbCharging()?'暂无读数':'—')+
  boardRead('芯片温度','暂无读数')+
  boardRead('上限保护',isPlan()&&board.chargeHold?'模拟保持':'r140 未接通'),
  '网页不读取实际电压和电流，也不估算剩余时间。')+
 (isPlan()&&usbPowered()?category('供电预演',toggle4('powerIssue','模拟充电中断',board.powerIssue)+
  (!board.powerIssue&&(!usbDacActive()||cfg.usbDacPower)?toggle4('chargeHold','模拟达到上限',board.chargeHold):''),
  '达到上限后维持供电，关闭预演条件后恢复充电。拔线会清除保持状态。'): '')+
 section4(line4('batteryUsage','电量统计','查看活动和耗电',chip4('timingPro',0))+line4('sleepInfo','待机与唤醒','屏幕休眠与整机待机',chip4('moon',4)))+planLink());
on('sync',()=>{
 if(!state.off||state.shutdown){
  clearTimeout(board.wakeTimer);board.sleep=false;board.wakeTimer=0;
  $('.rWake',el('blank'))?.remove()
 }
 if(state.shutdown)cancelBoardSessions()
});
on('key',key=>board.sleep&&key!=='power');
routes.sleepInfo=()=>featurePage('待机与唤醒',
 boardNote(isPlan()?'浅待机预演':'屏幕休眠',sleepBlock()||'播放器已暂停，5 秒后模拟定时唤醒。','moon')+
 category('熄屏时',flag4('wakeDouble','双击唤醒')+line4('sleep','睡眠定时',sleepLabel(),chip4('moon',4)),
 '按电源键熄屏，播放继续。开启双击后，轻点一次不会唤醒。')+
 (isPlan()?button4('standbyTest','预演 5 秒待机','moon','solid')+
 hint4('播放、传输、更新或 USB 连接时禁止进入。可按电源键提前唤醒，恢复到锁屏。'):'')+planLink());
addActions({
 standbyTest:doStandby,
 powerIssue:()=>{if(isPlan()&&usbPowered()){board.chargeHold=false;board.powerIssue=!board.powerIssue;paint()}},
 chargeHold:()=>{if(isPlan()&&usbPowered()&&!board.powerIssue){board.chargeHold=!board.chargeHold;paint()}}
});

