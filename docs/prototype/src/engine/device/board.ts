/**
 * device/board.ts
 * 由 legacy/index.html 拆分：原行 6743-6867
 */
import { tap } from '@/engine/core/actions';
import { stopSource } from '@/engine/core/audio-engine';
import { $, esc, fire, on } from '@/engine/core/dom';
import { cancelBlend } from '@/engine/core/media-deck';
import { speedRate, toggle } from '@/engine/core/playback';
import { switchOutput } from '@/engine/core/prefs-model';
import { scan4 } from '@/engine/core/scan';
import { changePeer, scanOnUsbChange, setUsbPeer, usbDacActive, usbFits } from '@/engine/core/usb';
import { wakeBoard } from '@/engine/device/aux-pages';
import { cancelBoardSessions } from '@/engine/device/recovery';
import { stopShare4 } from '@/engine/device/wireless';
import { row } from '@/engine/screens/library';
import { cfg, current, state, whenever } from '@/engine/state/store';
import { toast } from '@/engine/ui/kit';
import { closeOverlay } from '@/engine/ui/nav';
import { paint, syncPlay } from '@/engine/ui/render';
import { icon } from '@/engine/data/icons';
import { savePrefs } from '@/engine/core/save';

// Session-only fixtures. No page reads /proc, controls a driver or opens a USB device.
// Preferences in cfg are intentionally independent of the active connections here.
export const proposedAtLaunch = new URLSearchParams(location.search).get('mode')==='preview';
export const cardCases={
 observed:['只读 · 原因待查','核查时 TF 卡为只读。仅凭 ro 无法确定原因，仍可浏览和播放。'],
 sample:['可写样卡','文件整理只改变网页内的样卡，关闭后还原。'],
 protected:['主动保护','此卡开启了只读保护。可播放或复制到其他存储。'],
 error:['文件系统异常','系统已将卡挂为只读。请先备份可读取的内容，再检查卡片。'],
 absent:['未插卡','插入 TF 卡后可以浏览文件和刷新曲库。']
};
export const board={
 preview:proposedAtLaunch, card:proposedAtLaunch?'sample':'observed', exported:false,
 disk:'stock', failure:'', dual:false, chargeHold:false, powerIssue:false,
 receive:false, sendUntil:0, sleep:false, wakeTimer:0, previewUpdate:'idle'
};
export const isPlan=()=>board.preview;
export const tfHere=()=>board.card!=='absent'&&!board.exported;
export const tfWritable=()=>tfHere()&&board.card==='sample';
export const tfTitle=()=>board.exported?'已交给电脑':cardCases[board.card][0];
export const tfReason=()=>board.exported?'只读导出期间，本机暂停使用 TF 卡。请先在电脑上安全弹出。':cardCases[board.card][1];
export const tfBlock=()=>board.exported?'请先安全弹出 TF 卡':board.card==='absent'?'未插入 TF 卡':'TF 卡只读 · '+cardCases[board.card][0].replace('只读 · ','');
export const peerBusy=()=>board.receive||board.sendUntil>Date.now();
export const simName=()=>isPlan()?'方案预演':'r140 现状';
export const boardRead=(name,value)=>`<div class="rRead"><b>${esc(name)}</b><span>${esc(value)}</span></div>`;
export function boardNote(head,text,symbol='info',kind=''){
 return `<section class="rNote ${kind}">${icon(symbol,20)}<div><b>${esc(head)}</b><p>${esc(text)}</p></div></section>`
}

// Synthetic /proc/mounts rows plus a separate block inventory. Both USB and Files
// consume the same result. Only the preview recognises the stock mount root.
export const diskExamples={
 stock:['原厂 U 盘','/dev/sda1 /tmp/mass_storage/sda1 exfat rw 0 0'],
 legacy:['常规 U 盘','/dev/sda1 /usr/data/mnt/udisk_0 exfat rw 0 0'],
 dual:['双分区 U 盘','/dev/sda1 /tmp/mass_storage/sda1 exfat rw 0 0\n/dev/sda2 /run/media/Live\\040Set vfat ro 0 0']
};
export function simulatedMounts(text,blocks,preview){
 const found=new Map();
 for(const row of text.split('\n')){
  const [device,encoded,format,flags]=row.trim().split(/\s+/);
  if(!/^\/dev\/(?:block\/)?sd[a-z]+(?:[1-9]\d*)?$/.test(device)||!encoded||!format||!flags)continue;
  const path=encoded.replace(/\\(040|011|012|134)/g,(_,oct)=>String.fromCharCode(parseInt(oct,8)));
  const name=device.split('/').pop();
  const details=blocks.get(name);
  if(!details||!details.mounted||details.path!==path||!details.dev||details.dev!==details.mountDev)continue;
  if(path.split('/').slice(1).some(s=>!s||s==='.'||s==='..'))continue;
  if(!/^\/(?:(?:usr\/)?data\/mnt|mnt|(?:run\/)?media)\//.test(path)&&
     !(preview&&path==='/tmp/mass_storage/'+name))continue;
  found.set(details.dev,{name,path,format,readOnly:flags.split(',').includes('ro')})
 }
 const list=[...found.values()];
 return preview?list:list.slice(-1)
}
export function diskPartitions(){
 if(state.usbPeer!=='disk')return [];
 const mounts=new Map([
  ['sda1',{dev:'8:1',mountDev:'8:1',mounted:true,path:board.disk==='legacy'?'/usr/data/mnt/udisk_0':'/tmp/mass_storage/sda1'}],
  ['sda2',{dev:'8:2',mountDev:'8:2',mounted:true,path:'/run/media/Live Set'}]
 ]);
 return simulatedMounts(diskExamples[board.disk][1],mounts,isPlan())
}
export function pauseForRemoval(){
 if(state.playing)toggle();
 cancelBlend();
 stopSource();
 state.pausedTrack=null;
 syncPlay()
}
export function refreshCards(){
 if(scan4.job)scan4.job.cancelled=true;
 fire('mountsChanged');
 if(cfg.scanMode===1&&!board.exported&&!scan4.job&&tfHere())scanOnUsbChange()
}
export function chooseCard(id){
 if(!Object.hasOwn(cardCases,id)||id===board.card)return;
 if(board.exported)return toast('请先安全弹出 TF 卡');
 const removed=id==='absent'||board.card==='absent';
 board.card=id;
 if(!tfWritable())stopShare4();
 if(removed)refreshCards();
 paint('',true);toast('TF 卡 · '+tfTitle())
}
export function chooseDisk(id,open=false){
 if(!Object.hasOwn(diskExamples,id))return;
 if(state.usbPeer==='disk'&&id!==board.disk)setUsbPeer('');
 board.disk=id;
 if(state.usbPeer!=='disk')changePeer('disk',open);
 else if(open)tap('fmDrive');
 else paint()
}
export function switchPlan(next){
 if(next===isPlan())return;
 // Reconcile simulated services on mode changes. Keep a real cable fixture
 // plugged in so the exact same USB mount can be compared side by side.
 if(board.sleep)wakeBoard();
 const keepDecoder=state.usbPeer==='decoder';
 cancelBoardSessions();
 if(cfg.output==='USB DAC'||cfg.output==='S/PDIF'){
  if(state.playing)toggle();
  switchOutput(cfg.usbReturn);
 }
 board.preview=next;cancelBlend();
 if(keepDecoder&&!next)setUsbPeer('decoder');
 if(next&&state.usbPeer==='decoder'&&usbFits('decoder'))switchOutput('USB DAC');
 state.usbRate=0;board.failure=next&&!usbFits(state.usbPeer)?'角色与连接不匹配':'';
 if(usbDacActive()&&state.playing)toggle();
 if(!next&&cfg.output==='蓝牙'&&!cfg.linked)switchOutput(cfg.wiredOut);
 if(state.overlay)closeOverlay();
 refreshCards();savePrefs();paint('',true)
}

export function listenCount4(finish=false){
 if(!state.playing||state.countStart==null)return;
 const t=current(),ts=whenever(),delta=Math.max(0,ts-state.countStart);
 state.listenSec4=(state.listenSec4||0)+delta*speedRate();state.countStart=ts;
 const heard=state.listenSec4+(finish?.1:0),threshold=Math.min(240,t.len*.5);
 if(!state.countOnce4&&heard>=threshold){
  const old=cfg.stats[t.id]||{count:0};cfg.stats[t.id]={...old,count:old.count+1,at:Date.now()};state.countOnce4=true;savePrefs()
 }
}

on('reset4',()=>{
 cancelBoardSessions();
 Object.assign(board,{card:isPlan()?'sample':'observed',disk:'stock',failure:'',dual:false,powerIssue:false})
});
on("track",()=>{state.listenSec4=0;state.countOnce4=false});

