/**
 * overlays/quick-actions.ts
 * 由 legacy/index.html 拆分：原行 11532-11651
 */
import { showNow, tap } from '@/engine/core/actions';
import { onAudioError, player } from '@/engine/core/audio-engine';
import { esc, fmtHz, mmss, motion, on, pages } from '@/engine/core/dom';
import { leaf } from '@/engine/core/files';
import { cancelBlend } from '@/engine/core/media-deck';
import { isSpoken } from '@/engine/core/music-model';
import { elapsed, seek, speedRate, toggle } from '@/engine/core/playback';
import { headphones } from '@/engine/core/pro-settings';
import { systemDefaults } from '@/engine/core/system-prefs';
import { quickVoiceButton } from '@/engine/core/voicing';
import { behind } from '@/engine/data/home-widgets';
import { icon } from '@/engine/data/icons';
import { prefHooks } from '@/engine/data/options';
import { showQuickEditor } from '@/engine/overlays/quick-sheet';
import { sleepLabel } from '@/engine/screens/clock';
import { cfg, current, state, view } from '@/engine/state/store';
import { addActions, persist4, popup4 } from '@/engine/ui/extensions';
import { entries } from '@/engine/ui/guide';
import { toast } from '@/engine/ui/kit';
import { readLayout, settleLayout } from '@/engine/ui/motion-layout';
import { navigate } from '@/engine/ui/nav';
import { paint } from '@/engine/ui/render';

// Keep the two wide and three short controls, using the same actions as the
// underlying settings (including LO and high-gain confirmation dialogs).
export const quickActions={
 bt:['蓝牙','bluetooth','flip:bt',()=>cfg.bt],
 net:['Wi-Fi','wifi','flip:net',()=>cfg.net],
 voice:['听感','wavePro','voiceQuick',()=>cfg.voicingOn,'听感调校'],
 eq:['均衡器','sliders','eqOpen4',()=>cfg.graphicOn||cfg.peqOn||cfg.eqOn],
 sleep:['定时','moon','sleep',()=>!!(state.sleepAt||state.sleepEnd),'睡眠定时'],
 gain:['增益','gainPro','quickGain',()=>headphones()&&cfg.gainMode,'增益设置'],
 output:['输出','phones','output',()=>false,'输出选择'],
 gap:['衔接','timingPro','prefPick:gap',()=>!!cfg.gap,'无缝与交叉淡化'],
 fade:['淡入出','timingPro','prefFlag:fadeEdges',()=>cfg.fadeEdges,'淡入淡出'],
 led:['指示灯','lampIO','prefFlag:statusLed',()=>cfg.statusLed,'LED 指示灯'],
 usb:['USB','usbPro','usb',()=>!!state.usbPeer,'USB 工作模式'],
 order:['顺序','shuffle','mode',()=>!!cfg.random,'播放顺序']
};

export function quickGrid(edit=false,order=cfg.quickKeys){
 const buttons=order.map((k,i)=>{
   if(!edit&&k==='voice')return quickVoiceButton();
   const [label,ic,act,active,title]=quickActions[k],on=!!active();
   const text=!edit&&k==='sleep'&&on?(state.sleepEnd?'本曲':sleepLabel()):label;
   const toggle=['bt','net','led','fade'].includes(k),labelIcon=icon(ic,i<2?21:19)+text;
   return `<button data-act="${edit?'editQuick:'+i:act}" ${edit?'data-motion="'+k+'" aria-label="更换'+(title||label)+'按钮"':toggle?'aria-pressed="'+on+'"':''}
    class="${on&&!edit?'on':''}${k==='sleep'&&text.length>5?' timerLong':''}">${edit?'<span class="quickLabel">'+labelIcon+'</span>':labelIcon}</button>`
 });
 return `<div class="quickPair">${buttons.slice(0,2).join('')}</div><div class="quickPair soundQuick">${buttons.slice(2).join('')}</div>`
}
export function editQuick(pos){
 const current=cfg.quickKeys[pos];if(!current)return;
 popup4('替换「'+quickActions[current][0]+'」',Object.entries(quickActions)
   .sort(([a],[b])=>Number(cfg.quickKeys.includes(a))-Number(cfg.quickKeys.includes(b)))
   .map(([k,[name,ic,,,title]])=>['useQuick:'+pos+','+k,(title||name)+(cfg.quickKeys.includes(k)&&k!==current?' · 对调':''),ic,current===k]))
}
export function useQuick(arg,previous=readLayout(),velocity=null){
 const [n,k]=arg.split(','),pos=+n;
 if(!Object.hasOwn(quickActions,k)||!Number.isInteger(pos)||!cfg.quickKeys[pos])return;
 const was=cfg.quickKeys.indexOf(k);
 if(was>=0)cfg.quickKeys[was]=cfg.quickKeys[pos];
 cfg.quickKeys[pos]=k;persist4();settleLayout(previous,'',k,pages.lastElementChild,velocity)
}

// Optional music controls live within the existing title row in both layouts.
export function playerShortcuts(label=''){
 if(!cfg.abShow&&!cfg.speedShow)return label;
 const s=state.segment;
 const trackLabel=s&&!s.b?'A '+mmss(s.a):esc(current().format)+(cfg.abShow&&cfg.speedShow?'':' · '+fmtHz(current().rate));
 const info=label?`<button data-act="info" class="nowSource">${trackLabel}</button>`:'';
 const ab=cfg.abShow?`<button data-act="ab" class="abPro ${s?'on':''}" aria-label="${s?.b?'复读选项':s?'设置 B 点':'设置 A 点'}">${s?.b?'A↔B':s?'A–…':'A–B'}</button>`:'';
 const speed=cfg.speedShow?`<button data-act="speed" class="speedPro ${speedRate()!==1?'on':''}" aria-label="播放速度">${speedRate()}×</button>`:'';
 return `<div class="shortPro">${ab}${info}${speed}</div>`
}
export function segmentRange(){
 const s=state.segment;
 if(!s||!cfg.abShow||s.id!==state.cur)return '';
 const len=Math.max(.01,current().len);
 return `<em class="segmentPro" style="left:${100*s.a/len}%;width:${100*((s.b||s.a)-s.a)/len}%;border-right-width:${s.b?2:0}px"></em>`
}
export function changeSegment(s){
 state.segment=s;cancelBlend();paint()
}
export function markAB(){
 if(!cfg.abShow||isSpoken(current()))return;
 const s=state.segment,pos=elapsed();
 if(!s){
  if(current().len-pos<.5)return toast('起点太靠近结尾');
  changeSegment({a:pos,id:state.cur});toast('起点 '+mmss(pos)+' · 再按设终点',null,1150);return
 }
 if(s.b)return segmentOptions();
 if(pos<s.a+.5){toast('终点应比起点晚至少 0.5 秒',()=>changeSegment(null));return}
 changeSegment({...s,b:pos});seek(s.a);if(!state.playing)toggle();
 toast('复读 '+mmss(s.a)+' – '+mmss(pos))
}
export function segmentOptions(){
 const s=state.segment;if(!s)return;
 popup4('A–B · '+mmss(s.a)+(s.b?' – '+mmss(s.b):''),[
   ...(s.b?[['segmentStart','从 A 点重听','rewind'],['segmentB','重设 B 点','repeat']]:[]),
   ['segmentClear',s.b?'结束复读':'取消标记','close']
 ])
}

export function rewindSegment(){
 const s=state.compareLoop||state.segment;
 if(!s?.b||s.id!==state.cur||state.scrub!=null||!state.playing)return false;
 if(elapsed()<s.b-.007&&!(!current().demo&&player.ended))return false;
 seek(s.a);
 if(!current().demo&&player.paused)player.play().catch(onAudioError);
 return true
}
export function afterLibraryPick(){
 if(cfg.afterPick===1){paint();return}
 if(cfg.afterPick===2){if(view()!=='queue')navigate('queue');return}
 showNow()
}

if(!Array.isArray(cfg.quickKeys)||cfg.quickKeys.length!==5||new Set(cfg.quickKeys).size!==5||
  cfg.quickKeys.some(k=>!Object.hasOwn(quickActions,k)))cfg.quickKeys=systemDefaults().quickKeys;
addActions({
 editQuick,useQuick:arg=>useQuick(arg),quickGain:()=>{if(headphones())tap('prefPick:gainMode');else toast('切至 PO 或 BAL 后可调增益')},
 quickReset:()=>{const prev=readLayout();cfg.quickKeys=systemDefaults().quickKeys;persist4('已恢复默认按钮');settleLayout(prev)}
});
on('hold',btn=>{
 if(state.overlay!=='quick')return;
 const k=btn?.dataset.act,target={'settings':'quickPrefs','prefFlag:statusLed':'led','prefFlag:fadeEdges':'playFlow','output':'dac','quickGain':'levels'}[k];
 if(target){if(target==='quickPrefs')showQuickEditor();else tap(target);return true}
});
prefHooks.push((t,{f,flag,leaf,block})=>{
 t.quickPrefs=leaf('控制中心',[
  block('点按替换，拖动换位',[{...f('quickKeys','编辑快捷按钮',null,0,'','控制中心 自定义 快捷菜单'),custom:()=>`<div class="quickEditor" data-waiting="quickKeys">${behind()}${quickGrid(true)}</div>`}]),
  block('',[flag('cornerQuick','从底角上拉','上滑 手势 控制中心')],'默认从屏幕顶部下拉。开启后也能从任一底角上拉，底部中间仍可回主屏。'),
  block('',[{...f('quickReset','恢复默认按钮','rewind',6),skipSearch:true}])
 ])
});
addActions({
 ab:markAB,
 segmentClear:()=>changeSegment(null),
 segmentStart:()=>{if(state.segment){seek(state.segment.a);if(!state.playing)toggle()}},
 segmentB:()=>{if(state.segment)changeSegment({id:state.cur,a:state.segment.a})}
});
on('hold',b=>{if(b?.dataset.act==='ab'&&state.segment){segmentOptions();return true}});
on('leavingTrack',()=>{state.segment=null});

