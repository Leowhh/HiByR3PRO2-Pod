/**
 * core/prefs-model.ts
 * 由 legacy/index.html 拆分：原行 4479-4534
 */
import { fire, mmss, screen } from '@/engine/core/dom';
import { lineActive, volumeCap } from '@/engine/core/pro-settings';
import { migrateTone5 } from '@/engine/core/tone-banks';
import { cloneTone, seedParam } from '@/engine/core/tone';
import { voiceProfile } from '@/engine/core/voicing';
import { byId } from '@/engine/data/demo-library';
import { acc } from '@/engine/data/options';
import { cfg, state } from '@/engine/state/store';
import { cmd, toast, volume } from '@/engine/ui/kit';
import { navigate } from '@/engine/ui/nav';
import { listAction } from '@/engine/ui/rows';
import { topbar } from '@/engine/ui/screen-chrome';
import { savePrefs } from '@/engine/core/save';

// Listening preferences and the data that survives leaving a page.
export const layoutNames=['标准','沉浸'];
export const accents=[['日落橙','#ff602d','#c73e11'],['石榴红','#ff5d71','#c02246'],['海蓝','#59aeff','#125eaf'],['苔绿','#84ce8a','#267442'],['黑白','#f5f5ef','#222420'],
 ['石墨灰','#bec2c8','#3a4352'],['钴蓝','#4baaff','#0658b1'],['橘子','#ffa43c','#bf5906'],['梅紫','#d49adf','#82348a'],['鼠尾草绿','#99bda6','#497056'],['樱粉','#ff92b2','#ad2452'],['朱红','#ff5c55','#b62827']];

export const accentColor=()=>accents[cfg.accent][screen.classList.contains('light')?2:1];
export const totalTime=ids=>mmss(ids.reduce((acc,id)=>acc+(byId.get(id)?.len||0),0));
export const outputs=['3.5 mm','4.4 mm','USB DAC','蓝牙','S/PDIF','3.5 LO','4.4 LO'];
export const outputName=()=>cfg.output==='蓝牙'&&cfg.linked?cfg.linked:cfg.output;
export const snapshots=()=>({voicing:voiceProfile(),voicingOn:!!cfg.voicingOn,widthOn:cfg.widthOn,widthAmount:cfg.widthAmount,graphicOn:!!cfg.graphicOn,graphicVals:cfg.graphicVals?.slice(),gains:[...cfg.gains],eqOn:cfg.eqOn,preamp:cfg.preamp,peq:cloneTone(cfg.peq),peqOn:cfg.peqOn});
export function loadProfile(){
  const profile=cfg.outputEq[outputName()];
  migrateTone5(profile);
  const tune=profile?.voicing;
  cfg.voicingOn=!!profile?.voicingOn;cfg.voicingDepth=tune?.depth??1;cfg.voicingValues=tune?.values?.slice()||Array(10).fill(0);
  cfg.widthOn=!!profile?.widthOn;cfg.widthAmount=profile?.widthAmount??20;
  state.previousVoice=null;state.beforeTune=false;
  cfg.graphicOn=!!profile?.graphicOn;cfg.graphicVals=profile?.graphicVals?.slice()||Array(10).fill(0);
  cfg.peq=profile?.peq?cloneTone(profile.peq):seedParam();cfg.peqOn=!!profile?.peqOn;
  if(!profile){cfg.gains=[0,0,0,0,0];cfg.eqOn=false;cfg.preamp=0;return}
  cfg.gains=profile.gains.slice();cfg.eqOn=profile.eqOn;cfg.preamp=profile.preamp;
}
// A selected output is a listening profile. The browser keeps its current physical route.
export function switchOutput(out,peer=''){
  if(fire('beforeRoute',out))return;
  const old=outputName();
  if(cfg.perOutput)cfg.outputEq[old]=snapshots();
  cfg.outputLevels[old]=cfg.vol;
  if(cfg.output==='蓝牙')cfg.lastWireless=cfg.vol;else cfg.wiredOut=cfg.output;
  const wireless=out==='蓝牙';
  cfg.output=out;cfg.linked=wireless?peer:'';
  if(wireless&&peer)cfg.lastPeer=peer;
  if(wireless)cfg.bt=true;else cfg.wiredOut=out;
  const fallback=wireless?Math.min(cfg.vol,cfg.lastWireless??cfg.vol,cfg.outputLevels[cfg.wiredOut]??cfg.vol):cfg.vol;
  fire('afterRoute',out);
  if(cfg.perOutput)loadProfile();
  // LO is a fixed-level diagram only. It must never raise the browser's gain.
  volume(lineActive()?Math.min(cfg.vol,volumeCap()):cfg.outputLevels[outputName()]??fallback,false,true);
}
export function pageMyEq(){
  return `${topbar('我的预设',cmd('saveEq','保存当前音效','plus',22))}
    <div class="scroll fullList sets" data-touch="scroll">
    ${listAction('saveEq','保存当前音效','save','',false)}
    ${cfg.ownPresets.map((p,i)=>listAction('presetMenu:'+i,p.title,'sliders',p.gains.join(' '))).join('')}
    <p class="fine">预设保留五段增益和预放大档位，可在不同输出配置之间复用。</p></div>`
}
export function makeList(label,ids){
  let number=1,name=label||'队列 1';
  while(cfg.lists.some(q=>q.name===name))name=(label||'队列')+' '+(++number);
  cfg.lists.unshift({name,ids:[...ids]});
  if(!savePrefs()){cfg.lists.shift();toast('存储空间不足，未创建歌单');return ''}const shelf=state.stack.findLast(s=>s.id==='collections');if(shelf)shelf.focus=name;return name
}
export function storeQueue(){
  const name=makeList('',state.list);
  navigate('collections',{focus:name});toast('已保存为「'+name+'」')
}

if(!accents[cfg.accent])cfg.accent=0;

