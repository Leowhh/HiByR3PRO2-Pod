/**
 * core/voicing.ts
 * 由 legacy/index.html 拆分：原行 11968-12299
 */
import { ac, note, updateSound } from '@/engine/core/audio-engine';
import { colourNodes, proSwitch, setColourNodes } from '@/engine/core/audio-mix';
import { $, constrain, esc, mmss, on, pages, screen } from '@/engine/core/dom';
import { down, up } from '@/engine/core/gestures';
import { cancelBlend } from '@/engine/core/media-deck';
import { elapsed, seek, toggle } from '@/engine/core/playback';
import { canShape, mediaText } from '@/engine/core/pro-settings';
import { kindMap, normalizeTone, saveBlob, toneResponse } from '@/engine/core/tone';
import { icon } from '@/engine/data/icons';
import { options } from '@/engine/data/options';
import { bands, presets } from '@/engine/data/tone-presets';
import { openLayer } from '@/engine/overlays/layer';
import { cfg, current, scene, state, view } from '@/engine/state/store';
import { addActions, ask4, button4, fileInput4, input4, panels4, persist4, popup4, register } from '@/engine/ui/extensions';
import { cmd, playBtn, toast } from '@/engine/ui/kit';
import { navigate } from '@/engine/ui/nav';
import { paint, routes } from '@/engine/ui/render';
import { dbLabel, slider } from '@/engine/ui/rows';
import { topbar } from '@/engine/ui/screen-chrome';
import { savePrefs } from '@/engine/core/save';

// "听感调校" is the project's own voicing layer. Layout, presets and filter design belong to this prototype.
// The settings describe perceptions, never a measured response of a particular pair of headphones.
export const voicingGroups=[['音色',[0,1,2]],['低频',[3,4]],['人声',[5,6]],['细节',[7,8,9]]];
export const voiceAxes=[
 ['整体冷暖','清亮','温暖','同时调整低频和高频的倾斜度。'],
 ['声音厚度','轻薄','厚实','调整中低频的分量，保留低频下潜。'],
 ['空气感','柔和','通透','调整极高频的延伸感。'],
 ['低频下潜','轻盈','深沉','主要影响底鼓和低音的下潜。'],
 ['低音弹性','紧致','饱满','改变鼓点主体与低中频之间的比例。'],
 ['人声位置','靠后','靠前','改变中频与伴奏的相对突出程度。'],
 ['女声泛音','圆润','明亮','调节中高频的明亮度，也会影响同频乐器。'],
 ['齿音低段','柔和','清晰','调整约 5 kHz 附近的咬字力度。'],
 ['齿音高段','收敛','锐利','调整约 8 kHz 附近的嘶声和亮度。'],
 ['乐器起音','柔缓','利落','根据瞬时包络调节鼓点和拨弦的起音。']
];
export const houseVoices=[
 ['平直',[0,0,0,0,0,0,0,0,0,0]],
 ['人声靠前',[4,9,6,-3,-8,36,13,-17,-12,0]],
 ['低频紧实',[8,-6,0,42,-32,0,0,0,0,17]],
 ['弦乐通透',[-14,4,26,0,-7,7,14,0,-8,22]],
 ['柔和耐听',[26,12,2,4,0,8,-5,-24,-20,-25]]
].map(([name,values])=>({name,values,depth:1}));
export function readListeningPresets(items){
 if(!Array.isArray(items)||items.length>96)throw Error('听感预设数量无效');
 return items.map(item=>{
  if(typeof item?.name!=='string'||!item.name.trim()||item.name.length>36||
   ![0,1,2].includes(item.depth)||!Array.isArray(item.values)||item.values.length!==10||
   item.values.some(v=>!Number.isInteger(v)||Math.abs(v)>100))throw Error('无效的听感预设');
  return {name:item.name.trim(),depth:item.depth,values:item.values.slice()}
 })
}
export const voiceProfile=()=>({depth:cfg.voicingDepth,values:cfg.voicingValues.slice()});
export const matchesVoice=p=>p.depth===cfg.voicingDepth&&p.values.every((v,i)=>v===cfg.voicingValues[i]);
export function listeningName(){return cfg.listeningPresets.find(matchesVoice)?.name||houseVoices.find(matchesVoice)?.name||'自定义'}
// The named axes map to small overlapping filters. The last axis uses a stereo-linked envelope follower.
// Tuples hold the input axis, filter shape, frequency, Q and maximum gain, in dB.
export const colourMap=[
 [0,'LS',460,.7,2.9],[0,'HS',3800,.7,-2.2],[1,'PK',355,.78,3.8],[1,'PK',1050,1.15,-.8],
 [2,'HS',11000,.7,4.6],[3,'LS',62,.7,5.5],[3,'PK',104,1.2,-.55],[4,'PK',118,1.12,3.6],
 [4,'PK',240,1.05,1.2],[5,'PK',1560,.84,3.6],[5,'PK',420,.89,-.78],[6,'PK',3200,1.32,3.1],
 [6,'PK',6600,1.9,.55],[7,'PK',5050,2.14,4.8],[8,'PK',7800,2.45,5.1],[8,'PK',9700,2.2,.85]
];
export const edgeMap=[9,'PK',4550,.86,2.1];
export let shapeCache=null,edgeStage=null;
export const depthRatio=()=>[.5,1,1.45][cfg.voicingDepth];
export function voicingResponse(){
 const key=[...cfg.voicingValues,cfg.voicingDepth,ac?.sampleRate||48000,edgeStage?.state].join(',');
 if(shapeCache?.key===key)return shapeCache;
 const band=([i,type,f,q,max])=>({type,f,q,g:max*depthRatio()*cfg.voicingValues[i]/100,on:true,ch:0});
 const bands=colourMap.map(band);bands.push(band(edgeMap));
 const real=edgeStage?.state==='active';
 if(real)bands.at(-1).g=0;
 const response=toneResponse({bands});
 const impulse=cfg.voicingValues[9]/100*depthRatio()*3;
 const trim=Math.ceil((response.peak+(real?Math.max(0,impulse):0))*10)/10;
 return shapeCache={key,bands,curve:response.curves[0],trim,impulse}
}
export function makeColourChain(source){
 const nodes=[...colourMap,edgeMap].map(([i,type,f,q])=>{
  const node=ac.createBiquadFilter();node.type=kindMap[type];node.frequency.value=f;node.Q.value=q;
  source.connect(node);source=node;return node
 });
 setColourNodes(nodes);
 const dry=ac.createGain(),wet=ac.createGain(),sum=ac.createGain();
 source.connect(dry).connect(sum);wet.gain.value=0;wet.connect(sum);
 edgeStage={source,dry,wet,state:'idle'};
 return sum
}
// Make a real-time AudioWorklet available inside both the hosted preview and the offline file.
// If a browser cannot run the worklet, only the attack control falls back to a static presence filter.
export class LinkedAttack {
 constructor(rate){
  this.fast=0;this.slow=0;this.request=0;this.db=0;
  this.up=1-Math.exp(-1/(rate*.0018));this.down=1-Math.exp(-1/(rate*.021));
  this.smooth=1-Math.exp(-1/(rate*.039));this.slew=1-Math.exp(-1/(rate*.009))
 }
 run(ins,out){
  for(let j=0;j<out[0].length;j++){
   let level=0;
   for(let c=0;c<ins.length;c++)level=Math.max(level,Math.abs(ins[c][j]));
   this.fast+=(level-this.fast)*(level>this.fast?this.up:this.down);
   this.slow+=(level-this.slow)*this.smooth;
   const amount=Math.max(0,Math.min(1,(this.fast-1.42*this.slow)/(this.fast+.001)));
   this.db+=(this.request-this.db)*this.slew;
   const gain=Math.pow(10,amount*this.db/20);
   for(let c=0;c<out.length;c++)out[c][j]=(ins[c]?.[j]??ins[0]?.[j]??0)*gain
  }
 }
}
export async function prepareEdges(){
 if(edgeStage?.state!=='idle')return;
 const stage=edgeStage;
 let url;stage.state='starting';
 try{
  if(!ac.audioWorklet||!window.AudioWorkletNode)throw Error('No worklet');
  const code=LinkedAttack.toString()+`
  class AttackNode extends AudioWorkletProcessor{
   constructor(){super();this.control=new LinkedAttack(sampleRate);this.port.onmessage=e=>{this.control.request=e.data}}
   process(ins,outs){this.control.run(ins[0],outs[0]);return true}
  }
  registerProcessor('linked-attack',AttackNode);`;
  url=URL.createObjectURL(new Blob([code],{type:'text/javascript'}));
  await ac.audioWorklet.addModule(url);
  const node=new AudioWorkletNode(ac,'linked-attack',{numberOfInputs:1,numberOfOutputs:1,channelCount:2,channelCountMode:'explicit',outputChannelCount:[2]});
  stage.source.connect(node).connect(stage.wet);stage.node=node;stage.state='active';
  node.onprocessorerror=()=>{stage.state='fallback';updateSound();drawVoiceChart()}
 }catch{stage.state='fallback'}
 finally{if(url)URL.revokeObjectURL(url)}
 updateSound();drawVoiceChart()
}
export function mixColour(set,t){
 const s=scene(),preview=s.id==='studio'&&s.fromVoice&&s.monitor;
 const run=cfg.voicingOn&&!preview&&canShape(t,96000),on=run&&!state.beforeTune;
 if(run&&cfg.voicingValues[9]&&edgeStage?.state==='idle')prepareEdges();
 const r=run?voicingResponse():null;
 colourNodes.forEach((b,i)=>set(b.gain,on?r.bands[i].g:0));
 if(edgeStage){
  const active=on&&!!r.impulse&&edgeStage.state==='active';
  set(edgeStage.wet.gain,active?1:0);set(edgeStage.dry.gain,active?0:1);
  if(edgeStage.node)edgeStage.node.port.postMessage(active?r.impulse:0)
 }
 // Preserve the same protective headroom in both listening states.
 return r?.trim||0
}
export function drawVoiceChart(){
 if(view()!=='voicing')return;
 const n=$('.tuneChart',pages.lastElementChild);if(n)n.innerHTML=voiceChart()
}
export function voiceChart(){
 const t=current(),r=voicingResponse(),ok=canShape(t,96000);
 const response=r.curve||new Float32Array(171);
 const range=Math.max(6,Math.ceil(Math.max(...response.map(a=>Math.abs(a)))/3)*3);
 const points=Array.from(response,(v,i)=>(6+280*i/(response.length-1)).toFixed(1)+','+(23-v*18/range).toFixed(1)).join(' ');
 const mode=!ok?'当前音源不适用':!cfg.voicingOn?'已关闭':state.beforeTune?'调前':'调后';
 const fallback=cfg.voicingValues[9]&&edgeStage?.state==='fallback';
 const tip=!ok?'仅 PCM ≤ 96 kHz':fallback?'起音为静态近似':cfg.voicingValues[9]&&edgeStage?.state==='active'?'动态起音 · ±'+range+' dB':'曲线 · ±'+range+' dB';
 const dim=state.beforeTune||!cfg.voicingOn||!ok;
 return `<div><b>${mode}</b><span>${tip}</span></div>
 <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 292 46" aria-hidden="true">
 <defs><linearGradient id="tuneFill" x1="0" y1="0" x2="0" y2="1"><stop stop-color="currentColor" stop-opacity=".45"/><stop offset="1" stop-color="currentColor" stop-opacity=".03"/></linearGradient></defs>
 <g fill="none" stroke="var(--pSub)" stroke-width=".7" opacity=".32"><path d="M6 23H286"/><path stroke-dasharray="2 3" d="M43 2V44M100 2V44M165 2V44M222 2V44M258 2V44"/></g>
 <g opacity="${dim?.42:1}"><polygon fill="url(#tuneFill)" points="6,23 ${points} 286,23"/><polyline points="${points}" fill="none" stroke="currentColor" stroke-linejoin="round" stroke-width="2.15"/></g>
 ${dim?'<path d="M6 23H286" stroke="var(--fg)" stroke-width="1.7"/>':''}</svg>`
}
export function voiceControls(){
 const s=scene(),index=s.focusBand||0,group=voicingGroups[index],axes=group[1];
 const body=axes.map(i=>{
  const [name,l,r]=voiceAxes[i],value=cfg.voicingValues[i];
  return `<div class="tuneAxis">
  <button data-act="fineVoice:${i}" aria-label="微调${name}"><b>${name}</b><output data-val="voice${i}">${dbLabel(value)}</output></button>
  <span>${l}<input type="range" aria-label="${name}" data-slider="voice${i}" value="${value}" min="-100" max="100" step="1">${r}</span></div>`
 }).join('');
 const note=index===1?'下潜管低频延伸，弹性管鼓点的分量。':'人声位置影响远近，泛音调整明亮度。';
 return `<div class="tuneAxes">${body}${axes.length===2?`<p>${note}</p>`:''}</div>`
}
export function listeningFooter(){
 const repeat=state.compareLoop,enabled=cfg.voicingOn&&canShape(current(),96000);
 return `<div class="tuneCompare"><div>
  <button data-act="hearVoice:0" aria-pressed="${!enabled||!!state.beforeTune}">调前</button>
  <button data-act="hearVoice:1" aria-pressed="${enabled&&!state.beforeTune}">调后</button></div>
  <button data-act="compareLoop" aria-pressed="${!!repeat}" aria-label="${repeat?'停止循环试听':'循环试听八秒'}">${icon('repeat',19)}${repeat?Math.round(repeat.b-repeat.a):8} 秒</button></div>`
}

export function refreshVoice(){
 if(view()!=='voicing')return;
 const n=pages.lastElementChild;if(!$('.tuneChart',n))return;
 drawVoiceChart();
 $('[data-act=pickVoice] b',n).textContent=listeningName();
 const sw=$('.switchPro',n);sw.setAttribute('aria-checked',String(cfg.voicingOn));$('.switch',sw).classList.toggle('on',cfg.voicingOn);
 if(!$('.tuneCompare :focus',n))$('.tuneCompare',n).outerHTML=listeningFooter()
}
export function applyVoice(p){
 cfg.voicingValues=p.values.slice();cfg.voicingDepth=p.depth;cfg.voicingOn=true;state.beforeTune=false;
 savePrefs();updateSound();paint()
}
export function editVoice(i,value){
 cfg.voicingValues[i]=constrain(Math.round(value),-100,100);
 cfg.voicingOn=true;state.beforeTune=false;
 savePrefs();updateSound();refreshVoice()
}

export function compareWindow(){
 if(state.compareLoop){state.compareLoop=null;paint();return}
 const end=current().len||0;if(end<.5)return toast('音频太短，无法循环试听');
 const a=constrain(elapsed(),0,Math.max(0,end-8)),b=Math.min(end,a+8);
 state.compareLoop={id:state.cur,a,b};cancelBlend();seek(a);if(!state.playing)toggle();paint()
}
export function hearVoice(on){
 if(!canShape(current(),96000)){voiceDetails();return}
 if(on&&!cfg.voicingOn){cfg.voicingOn=true;savePrefs()}
 state.beforeTune=!on;updateSound();
 if(state.compareLoop){seek(state.compareLoop.a);if(!state.playing)toggle()}
 paint()
}
export function leaveCompare(){
 state.compareLoop=null;if(state.beforeTune){state.beforeTune=false;updateSound()}
}

export function voiceDetails(){
 const r=voicingResponse(),s=state.compareLoop;
 const currentSource=mediaText(),info=canShape(current(),96000)?'可用':'暂不适用';
 const note=!cfg.voicingValues[9]?'乐器起音保持原样。':edgeStage?.state==='active'?'乐器起音使用动态包络处理。':edgeStage?.state==='fallback'?'此浏览器使用静态滤波近似起音。':'开始试听后启用起音处理。';
 openLayer('proHelp',{title:'听感调校',body:[
  currentSource+' · '+info+'。适用于 96 kHz 及以下的 PCM，跳过 DSD 和 MQA。',
  '曲线显示本页的静态频响。'+note+'两边共用 '+r.trim.toFixed(1)+' dB 的预衰减，保留其他音效。',
  s?'正在循环 '+mmss(s.a)+' 至 '+mmss(s.b)+'。切换调前、调后会从同一点重听。':'点「8 秒」循环当前片段。点参数名可逐级微调，离开本页结束对比。'
 ]})
}
export function pickVoice(){
 const rows=[...cfg.listeningPresets,...houseVoices];
 popup4('听感预设',rows.map((p,i)=>['loadVoice:'+i,p.name,i<cfg.listeningPresets.length?'save':'curve',p.name===listeningName()]).concat([['saveVoice','保存当前调校','plus']]))
}
export function chooseVoice(i){
 const rows=[...cfg.listeningPresets,...houseVoices],p=rows[i];if(!p)return;
 const before=voiceProfile(),enabled=cfg.voicingOn;applyVoice(p);
 state.previousVoice={before,enabled};
}
export function undoVoice(){
 const old=state.previousVoice;if(!old)return;
 state.previousVoice=null;
 cfg.voicingOn=old.enabled;cfg.voicingValues=old.before.values.slice();cfg.voicingDepth=old.before.depth;
 state.beforeTune=false;updateSound();persist4()
}
export function setListeningBank(items,caption,undo=true){
 const prior=cfg.listeningPresets;
 if(items.length>96)return toast('请先清理不用的听感预设');
 cfg.listeningPresets=items;
 if(!savePrefs()){cfg.listeningPresets=prior;return toast('空间不足，预设未保存')}
 paint();toast(caption,undo?()=>{cfg.listeningPresets=prior;persist4()}:null)
}
export function voiceToPEQ(){
 // Transfer only the static filters. The applied profile stays intact until confirmation.
 const curve=voicingResponse().bands.slice(0,colourMap.length).map(b=>({...b,g:Math.round(b.g*1000)/1000}));
 const draft=normalizeTone({trim:null,bands:curve}),first=curve.findIndex(b=>b.g!==0);
 ask4('转到 PEQ 微调？','复制静态曲线，保留原听感参数。动态起音不会转入。试听时暂停听感调校，应用后切换到 PEQ。','继续',()=>{
  navigate('studio',{draft,which:Math.max(0,first),monitor:false,fromVoice:true})
 })
}
export function saveVoice(){
 const old=cfg.listeningPresets.find(matchesVoice);
 input4('保存听感预设','预设名称',old?.name||'我的调校 '+(cfg.listeningPresets.length+1),name=>{
  name=name.trim();if(!name)return toast('请输入名称');
  if(houseVoices.some(p=>p.name===name))return toast('该名称已用于内置预设');
  const existing=cfg.listeningPresets.filter(p=>p.name!==name);
  const commit=()=>setListeningBank([{name,...voiceProfile()},...existing],'听感预设已保存');
  if(existing.length<cfg.listeningPresets.length)return ask4('替换同名预设？','将更新「'+name+'」的十项听感和调节幅度。','替换',commit);
  commit()
 },16)
}
export function voiceMenu(){
 popup4('听感调校',[
  ['saveVoice','存为个人预设','save'],['voiceToPEQ','转到 PEQ 微调','curve'],['voiceFiles','管理与分享预设','folder'],
  ['setDepth','调节幅度 · '+options.voicingDepth[cfg.voicingDepth],'sliders'],
  ['voiceDetails','关于曲线与试听','info'],
  ...(state.previousVoice?[['undoVoice','撤销上次切换','rewind']]:[]),['resetVoice','重置全部听感','rotate']
 ])
}
export function voiceFiles(){
 popup4('个人预设',[
  ['voiceImport','导入听感预设','import'],['exportVoice','导出当前调校','save'],
  ...(cfg.listeningPresets.length?[['exportVoices','导出全部预设','folder'],['removeVoice','删除个人预设','minusCircle']]:[])
 ])
}
export function exportVoicePack(rows){
 saveBlob('R3-听感调校.json',JSON.stringify({format:'R3-voicing/1',presets:rows},null,2),'application/json')
}
export function importVoicePack(raw){
 const data=JSON.parse(raw);if(data?.format!=='R3-voicing/1')throw Error('文件格式无效');
 const items=readListeningPresets(data.presets),known=new Set([...cfg.listeningPresets,...houseVoices].map(r=>r.name));
 const add=[];
 for(const p of items){if(!known.has(p.name)){known.add(p.name);add.push(p)}}
 if(!add.length)return toast('没有新预设，同名项已保留');
 if(cfg.listeningPresets.length+add.length>96)return toast('剩余预设空间不足');
 setListeningBank([...add,...cfg.listeningPresets],'已导入 '+add.length+' 个听感预设')
}

export function fineVoice(i){if(voiceAxes[i])openLayer('fineVoice',i)}

// The pull-down control has the same stored state as the editor.
// A flat curve has no audible on/off comparison. Lead to the first edit instead.
export function auditioningTransfer(){return view()==='studio'&&scene().fromVoice&&scene().monitor}
export function quickVoiceButton(){
 const active=cfg.voicingOn&&!state.beforeTune&&!auditioningTransfer()&&canShape(current(),96000);
 const hint=!cfg.voicingValues.some(Boolean)?'选择预设或手动调校':'轻点开关，长按调校';
 return `<button data-act="voiceQuick" aria-label="听感调校，${hint}" title="${hint}" aria-pressed="${!!active}" class="${active?'on':''}">${icon('wavePro',19)}听感</button>`
}

routes.voicing=()=>{
 const group=scene().focusBand||0;
 return topbar('听感调校',cmd('voiceMenu','保存、重置与说明','more',22))+
 `<div class="tuneTop">${playBtn('studioPlay')}<button data-act="pickVoice"><b class="oneLine">${esc(listeningName())}</b>${icon('down',15)}</button>${proSwitch('voicingOn','开启听感调校')}</div>
 <button data-act="voiceDetails" class="tuneChart" aria-label="查看频响与预衰减">${voiceChart()}</button>
 <div class="tuneTabs">${voicingGroups.map(([g],i)=>`<button aria-pressed="${i===group}" data-act="selectVoiceTab:${i}">${g}</button>`).join('')}</div>
 ${voiceControls()}${listeningFooter()}`
};
screen.addEventListener('input',e=>{
 const id=e.target.dataset.slider||'';if(!/^voice\d$/.test(id))return;
 editVoice(+id.at(-1),+e.target.value);
 const node=$('[data-val="'+id+'"]',pages.lastElementChild);if(node)node.textContent=dbLabel(+e.target.value)
});
on('leave',id=>{if(id==='voicing')leaveCompare()});
on('leavingTrack',leaveCompare);
on('reset4',leaveCompare);
fileInput4('voiceImport','.json,application/json',false,async files=>{
 const f=files[0];if(!f||f.size>130000)return toast('请选择小于 130 KB 的预设文件');
 try{importVoicePack(await f.text())}catch{toast('请选择本播放器的听感预设 JSON')}
});
panels4.set('fineVoice',i=>{
 const [name,l,r,tip]=voiceAxes[i];
 return `<div class="veil" data-act="close"></div><div class="tray question4 fineVoice" role="dialog" aria-label="${name}" data-touch="tray">
 <h3>${name}</h3><p>${tip}</p>
 <div class="tuneStep"><button data-act="changeVoice:-1" aria-label="${l}一级">−</button><strong>${dbLabel(cfg.voicingValues[i])}</strong><button data-act="changeVoice:1" aria-label="${r}一级">+</button></div>
 <div class="twin4">${button4('changeVoice:0','恢复居中')}${button4('close','完成','','solid')}</div></div>`
});
addActions({
 voiceToPEQ,voiceMenu,pickVoice,voiceDetails,saveVoice,undoVoice,voiceFiles,compareLoop:compareWindow,
 fineVoice:i=>fineVoice(+i),
 changeVoice:(d,i)=>{editVoice(i,+d?cfg.voicingValues[i]+(+d):0);paint();fineVoice(i)},
 selectVoiceTab:i=>{scene().focusBand=+i;paint()},
 hearVoice:s=>hearVoice(+s===1),loadVoice:i=>chooseVoice(+i),resetVoice:()=>chooseVoice(cfg.listeningPresets.length),
 setDepth:()=>popup4('调节幅度',options.voicingDepth.map((n,i)=>['prefOpt:voicingDepth,'+i,n+' · '+['0.5×','1×','1.45×'][i],'',cfg.voicingDepth===i])),
 removeVoice:()=>popup4('删除个人预设',cfg.listeningPresets.map((t,i)=>['removeVoiceAt:'+i,t.name,'minusCircle'])),
 removeVoiceAt:i=>{const item=cfg.listeningPresets[+i];if(item)setListeningBank(cfg.listeningPresets.filter(p=>p!==item),'预设已移除')},
 exportVoice:()=>exportVoicePack([{name:cfg.listeningPresets.find(matchesVoice)?.name||'调校 · '+listeningName(),...voiceProfile()}]),
 exportVoices:()=>exportVoicePack(cfg.listeningPresets)
});
register('voiceQuick',()=>{
 if(auditioningTransfer())return toast('正在试听 PEQ 草稿');
 if(!cfg.voicingValues.some(Boolean))return navigate('voicing');
 if(!canShape(current(),96000))return voiceDetails();
 cfg.voicingOn=!!state.beforeTune||!cfg.voicingOn;
 state.beforeTune=false;
 updateSound();persist4(cfg.voicingOn?'已开启听感 · 长按调校':'已关闭听感 · 长按调校')
});

