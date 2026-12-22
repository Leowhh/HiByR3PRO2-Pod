/**
 * core/tone.ts
 * 由 legacy/index.html 拆分：原行 5958-6260
 */
import { power, unlock } from '@/engine/core/actions';
import { ac, updateSound } from '@/engine/core/audio-engine';
import { graphicProfile } from '@/engine/core/audio-mix';
import { $, constrain, el, layer, on, pad, pages, screen } from '@/engine/core/dom';
import { readTextFile } from '@/engine/core/files';
import { down } from '@/engine/core/gestures';
import { step } from '@/engine/core/playback';
import { outputName } from '@/engine/core/prefs-model';
import { routeStereo4, setMatrix4 } from '@/engine/core/routing';
import { icon, paths } from '@/engine/data/icons';
import { bands, toneDefaults } from '@/engine/data/tone-presets';
import { openLayer, paintRange } from '@/engine/overlays/layer';
import { tray } from '@/engine/overlays/quick';
import { bandPicker4, bankName4, eqHeader4 } from '@/engine/screens/eq-bank';
import { row } from '@/engine/screens/library';
import { screenScale } from '@/engine/stage/index';
import { cfg, scene, state } from '@/engine/state/store';
import { entries } from '@/engine/ui/guide';
import { cmd, playBtn, toast } from '@/engine/ui/kit';
import { back, closeOverlay } from '@/engine/ui/nav';
import { paint, routes } from '@/engine/ui/render';
import { savePrefs } from '@/engine/core/save';

// Ten bands at first, expandable to thirty. The graph and the live stereo signal use the same BiquadFilter settings.
export const bandKinds={PK:'峰值',LS:'低架',HS:'高架'},kindMap={PK:'peaking',LS:'lowshelf',HS:'highshelf'};
export const sides=['双声道','左声道','右声道'];
export const seedParam=(values=[])=>({trim:null,bands:[31,63,125,250,500,1000,2000,4000,8000,16000].map((f,i)=>({f,g:values[i]||0,q:1.41,type:'PK',on:true,ch:0}))});
export const maxBands4=30;
export function spareBand4(i){
 return seedParam().bands[i]||{f:Math.round(20*1000**((i-9)/21)),g:0,q:1.41,type:'PK',on:true,ch:0}
}
export function resizeTone4(profile,n){
 while(profile.bands.length<n)profile.bands.push(spareBand4(profile.bands.length));
 profile.bands.length=n;return profile
}
export const cloneTone=x=>JSON.parse(JSON.stringify(x));
export { toneDefaults };
export const toneFmt=(v,d=1)=>(v>0?'+':'')+Number(v).toFixed(d);
export const freqX=f=>Math.log10(f/20)/3;
export const xFreq=x=>Math.round(20*1000**constrain(x,0,1));
export const formatHz=v=>v>=1000?+(v/1000).toFixed(2)+'k':v;
export const touchParams={trimL:['左声道预放大','dB',-24,12,.1],trimR:['右声道预放大','dB',-24,12,.1],f:['频率','Hz',20,20000,.01],g:['增益','dB',-24,24,.1],q:['Q 值','',.1,16,.01],trim:['预放大','dB',-24,12,.1]};
export let monitorContext,measureNode,toneStages=null;
export function normalizeTone(raw){
 if(!Array.isArray(raw?.bands)||!raw.bands.length||raw.bands.length>maxBands4)throw Error('range');
 const p=resizeTone4(seedParam(),Math.max(10,raw.bands.length));p.trim=raw.trim??null;
 const within=(v,min,max)=>Number.isFinite(v)&&v>=min&&v<=max;
 if(raw.stereoTrim!=null){
  if(!Array.isArray(raw.stereoTrim)||raw.stereoTrim.length!==2||!raw.stereoTrim.every(value=>within(value,-24,12)))throw Error('side trim');
  p.stereoTrim=[...raw.stereoTrim]
 }
 if(p.trim!==null&&!within(p.trim,-24,12))throw Error('trim');
 p.bands.forEach((b,i)=>{
  const row=raw.bands[i];if(!row){b.on=false;return}
  if(!within(row.f,20,20000)||!within(row.g,-24,24)||!within(row.q,.1,16)||!Object.hasOwn(bandKinds,row.type)||![0,1,2].includes(row.ch)||typeof row.on!=='boolean')throw Error('band');
  p.bands[i]={f:row.f,g:row.g,q:row.q,type:row.type,on:row.on,ch:row.ch}
 });return p
}

export function applyBand(node,b,ch,active,set){
 const type=kindMap[b.type];if(node.type!==type)node.type=type;
 set(node.frequency,b.f);set(node.Q,b.q);set(node.gain,active&&b.on&&b.f<node.context.sampleRate/2&&(!b.ch||b.ch===ch)?b.g:0)
}
export const samples=Float32Array.from({length:171},(_,i)=>20*1000**(i/170));
export const measure4=new Map();
export function toneResponse(p,rate=ac?.sampleRate||48000){
 if(!measure4.has(rate)){
  const Offline=window.OfflineAudioContext||window.webkitOfflineAudioContext;
  if(!Offline)return {curves:[],peak:0};
  monitorContext=new Offline(1,16,rate);measure4.set(rate,monitorContext.createBiquadFilter());
 }
 measureNode=measure4.get(rate);
 const curves=[new Float32Array(samples.length),new Float32Array(samples.length)];
 const mag=new Float32Array(samples.length),angle=new Float32Array(samples.length);
 if(p.stereoTrim)curves.forEach((row,i)=>row.fill(p.stereoTrim[i]));
 for(const b of p.bands){
  if(!b.on||!b.g)continue;
  applyBand(measureNode,b,b.ch,true,(n,v)=>n.value=v);measureNode.getFrequencyResponse(samples,mag,angle);
  for(let c=0;c<2;c++)if(!b.ch||b.ch===c+1)for(let i=0;i<mag.length;i++)curves[c][i]+=20*Math.log10(Math.max(.00001,Number.isFinite(mag[i])?mag[i]:1))
 }
 return {curves,peak:Math.max(0,...curves[0],...curves[1])}
}
export function preTrim(p,peak){return p.trim??-Math.min(24,Math.ceil((peak??toneResponse(p).peak)*10)/10)}
export function activeTone(){const s=scene();return s.id==='studio'&&s.monitor?s.draft:cfg.peqOn?cfg.peq:graphicProfile()}
export function makeStereoChain(input,output){
 const stereo=ac.createGain();stereo.channelCountMode='explicit';stereo.channelCount=2;input.connect(stereo);
 const split=ac.createChannelSplitter(2),join=ac.createChannelMerger(2);stereo.connect(split);
 toneStages=[0,1].map(index=>{
  const side=ac.createGain();let last=side;split.connect(side,index);
  const cascade=cfg.peq.bands.map(()=>{const b=ac.createBiquadFilter();last.connect(b);last=b;return b});
  const direct=ac.createGain();last.connect(direct);direct.connect(join,0,index);
  const delay=ac.createDelay(.01),low=ac.createBiquadFilter(),send=ac.createGain();
  low.type='lowpass';low.frequency.value=720;low.Q.value=.65;delay.delayTime.value=.00028;
  last.connect(low).connect(delay).connect(send);send.gain.value=0;send.connect(join,0,1-index);
  return {cascade,direct,send,side,low}
 });
 routeStereo4(join,output)
}
export function mixStudio(p,set){
 setMatrix4(set);
 const mix=!cfg.mono&&['3.5 mm','4.4 mm','蓝牙'].includes(cfg.output)?[0,.08,.16,.25][cfg.crossfeed]:0;
 toneStages?.forEach(({cascade,direct,send,side,low},ch)=>{
  const rows=(p||cfg.peq).bands;
  // Grow only on demand. Bypass surplus biquads when a shorter preset is recalled.
  if(rows.length>cascade.length){
   let last=cascade.at(-1);last.disconnect();
   while(cascade.length<rows.length){const next=ac.createBiquadFilter();last.connect(next);cascade.push(next);last=next}
   last.connect(direct);last.connect(low)
  }
  set(side.gain,10**((p?.stereoTrim?.[ch]||0)/20));
  cascade.forEach((node,i)=>rows[i]?applyBand(node,rows[i],ch+1,!!p,set):set(node.gain,0));
  set(direct.gain,1-mix);set(send.gain,mix)
 })
}
export function drawTone(){
 const s=scene(),p=s.draft,idx=s.which,b=p.bands[idx],l=16,r=278,y=v=>81-constrain(v,-25,25)*2.65;
 const {curves,peak}=toneResponse(p);s.peak=peak;
 const stereo=!!p.stereoTrim||p.bands.some(v=>v.on&&v.ch);
 let paths='';
 for(const [c,curve] of curves.entries()){
   if(!stereo&&c===1)continue;
   const d=Array.from(curve,(v,i)=>`${i?'L':'M'}${(l+r*i/(curve.length-1)).toFixed(1)} ${y(v).toFixed(1)}`).join('');
   paths+=`<path d="${d}L${l+r} 153H${l}Z" fill="url(#glow${c})"/><path d="${d}" stroke="${c?'#58c9fa':'var(--curve)'}" stroke-width="2.25" stroke-linecap="round" fill="none"/>`
 }
 const dots=p.bands.map((v,i)=>`<circle cx="${l+freqX(v.f)*r}" cy="${y(v.g)}" r="${i===idx?7:4.1}" stroke="${i===idx?'var(--curveInk)':v.ch===2?'#62ccfb':'var(--curve)'}" stroke-width="${i===idx?2:1.6}" fill="${i===idx?'var(--curve)':'var(--chart)'}" opacity="${v.on?1:.38}"/>`);
 return `<svg viewBox="0 0 310 177" aria-hidden="true" width="310" height="177">
 <defs>${['var(--curve)','#58c9fa'].map((c,i)=>`<linearGradient id="glow${i}" x1="0" x2="0" y1="0" y2="1"><stop stop-color="${c}" stop-opacity=".24"/><stop offset="1" stop-color="${c}" stop-opacity="0"/></linearGradient>`).join('')}</defs>
 ${[-24,-12,0,12,24].map(g=>`<path d="M16 ${y(g)} H294" stroke="currentColor" opacity="${g===0?.32:.105}"/>`).join('')}
 ${[20,50,100,200,500,1000,2000,5000,10000,20000].map((f,i)=>`<path d="M${l+freqX(f)*r} 16V145" stroke="currentColor" opacity=".09"/>${[0,2,5,8,9].includes(i)?`<text x="${l+freqX(f)*r}" y="168" font-size="11" text-anchor="middle" fill="var(--muted)">${formatHz(f)}</text>`:''}`).join('')}
 ${paths}${dots.filter((_,i)=>i!==idx).join('')}${dots[idx]}
 <text x="20" y="13" fill="var(--muted)" font-size="11">+24 dB</text>
 <text x="20" y="141" fill="var(--muted)" font-size="11">−24</text>
 ${stereo?'<text x="254" y="14" fill="var(--curve)" font-size="11">L</text><text x="274" y="14" fill="#58c9fa" font-size="11">R</text>':''}</svg>`
}
export function toneDirty(s=scene()){return s.id==='studio'&&s.draft&&JSON.stringify(s.draft)!==JSON.stringify(cfg.peq)}
export function toneValues(s){
 const b=s.draft.bands[s.which];
 return {f:b.f,g:toneFmt(b.g),q:b.type==='PK'?b.q.toFixed(2):'—',trim:(s.draft.trim==null?'自动 ':'')+toneFmt(preTrim(s.draft,s.peak))+' dB'}
}
export function toneStudio(){
 const s=scene();if(!s.draft){s.draft=cloneTone(cfg.peq);s.which=4;s.monitor=false}
 s.which=constrain(s.which??0,0,s.draft.bands.length-1);
 const b=s.draft.bands[s.which],curve=drawTone(),vals=toneValues(s);
 return `${eqHeader4(2,cmd('toneMenu','预设和导入导出','more',24))}<div class="tonePage">
  <div class="toneStrip"><button data-act="toneToggle" aria-pressed="${cfg.peqOn}"><i></i>${cfg.peqOn?'已启用':'未启用'}</button><button data-act="precise:trim">预放大 <b data-read="trim">${vals.trim}</b>${icon('right',13)}</button></div>
  <div class="curvePlot" data-touch="curve" role="group" aria-label="频响曲线，拖动圆点调整频率与增益">${curve}</div>
  <div class="toneRail">${cmd('prevBand','上一段','back',18)}<button data-act="bandList">${pad(s.which+1)}${icon('down',14)}</button>${cmd('nextBand','下一段','right',18)}<button data-act="filterKind">${bandKinds[b.type]}</button><button data-act="bandChannel">${sides[b.ch]}</button>${cmd('bandOff',b.on?'旁路此段':'启用此段','power',17,b.on?'lit':'')}</div>
  <div class="toneValues">${['f','g','q'].map(k=>`<button data-act="precise:${k}" aria-label="${touchParams[k][0]}"><small>${touchParams[k][0]} ${touchParams[k][1]}</small><strong data-read="${k}">${vals[k]}</strong></button>`).join('')}</div>
  <div class="toneFoot">${playBtn('studioPlay')}<button class="preview" aria-pressed="${s.monitor}" data-act="monitor">${s.monitor?'还原试听':'试听草稿'}</button><button class="commit" data-act="toneApply">${toneDirty()?'应用更改':'应用'}</button></div>
 </div>`
}

export function repaintCurve(){
 const s=scene(),node=$('.page:last-child .curvePlot',pages);if(!node)return;
 node.innerHTML=drawTone();
 const vals=toneValues(s);for(const [k,v] of Object.entries(vals))$('[data-read="'+k+'"]',pages.lastElementChild).textContent=v;
 $('.commit',pages.lastElementChild).textContent=toneDirty()?'应用更改':'应用';
 if(s.monitor)updateSound()
}
export function beginCurve(g,x,y){
 const rect=g.area.getBoundingClientRect(),base=screen.getBoundingClientRect();
 g.ox=(rect.x-base.left)/screenScale;g.oy=(rect.y-base.top)/screenScale;
 const s=scene();g.snapshot=cloneTone(s.draft);
 const scores=s.draft.bands.map((b,i)=>[i,Math.hypot(16+freqX(b.f)*278-x+g.ox,81-b.g*2.65-y+g.oy)]);
 s.which=scores.sort((a,b)=>a[1]-b[1])[0][0];g.focus=s.which;
}
export function dragCurve(g,x,y){
 const s=scene();if(!s.draft||Math.hypot(x-g.x,y-g.y)<4)return;
 const b=s.draft.bands[g.focus];b.f=xFreq((x-g.ox-16)/278);b.g=constrain(Math.round((81-y+g.oy)*10/2.65)/10,-24,24);
 repaintCurve()
}
export function precisePanel(k){
 const [label,unit,min,max,step]=touchParams[k],s=scene();
 const num=k==='trim'?preTrim(s.draft,s.peak):k.startsWith('trim')?(s.draft.stereoTrim?.[+(k==='trimR')]||0):s.draft.bands[s.which][k];
 return `<div class="veil" data-act="close"></div><div class="tray tuneTray" data-touch="tray"><div class="trayH"><strong>${label} ${unit}</strong>${cmd('close','取消','close',21)}</div>
 <div class="dialWrap">${cmd('nudge:-1','减小','minus',20)}<input type="number" step="${step}" min="${min}" max="${max}" value="${num}" inputmode="decimal" aria-label="${label}" id="valTone">${cmd('nudge:1','增加','plus',20)}</div>
 <input class="toneDial" type="range" data-slider="fineTone" aria-label="${label}滑杆" min="${min}" max="${max}" step="${step}" value="${num}"/>
 <div class="dialNotes"><small>${min}</small>${k==='trim'?'<button data-act="trimAuto">自动预放大</button>':''}<small>${max}</small></div>
 <button class="doneTune" data-act="exactDone">确定</button></div>`
}
export function toneSlider(key,v,n){
 if(key==='fineTone'){el('valTone').value=v;return true}
 if(key==='unlock'){if(v>94)unlock();return true}
 return !key
}
export function keepTonePanel(k,arg){
 if(k==='nudge'||k==='exactDone'){
  const key=state.shade,entry=el('valTone'),val=entry.valueAsNumber,[label,unit,min,max,step]=touchParams[key];
  if(k==='nudge'){
   const next=constrain(Math.round(((val||0)+Number(arg)*step)*100)/100,min,max);entry.value=next;
   const range=$('.toneDial',layer);range.value=next;paintRange(range);return true
  }
  if(!Number.isFinite(val)||val<min||val>max){toast('请输入 '+min+' 到 '+max+' 之间的数值');return true}
  const s=scene(),result=Number(val.toFixed(step===1?0:step===.1?1:2));
  if(key==='trim')s.draft.trim=result;
  else if(key.startsWith('trim')){s.draft.stereoTrim??=[0,0];s.draft.stereoTrim[+(key==='trimR')]=result}
  else s.draft.bands[s.which][key]=result;
  closeOverlay();repaintCurve();return true
 }
 if(k==='saveTName'){
  const title=el('peqName').value.trim().slice(0,28);if(!title){toast('请输入名称');return true}
  if(cfg.tonePresets.some(p=>p.name===title)){toast('已有同名预设');return true}
  cfg.tonePresets.unshift({name:title,profile:cloneTone(scene().draft)});savePrefs();closeOverlay();toast('已保存「'+title+'」');return true
 }
 return false
}

export function toneLayer(name,arg){
 const s=scene();
 switch(name){
  case 'toneMenu':return tray('参数均衡器 · '+outputName(),[
   ['toneLibrary','载入预设','sliders'],['bandCount4','频段数量 · '+s.draft.bands.length+' 段','curve'],['stereoTrim4','分声道预放大','sliders'],['eqBank4','预设管理与批量导入','save'],['simple4','简易均衡器','eq'],['saveTone','存为新预设','save'],['choosePeq','导入参数文件','import'],['pin:studio','添加到主屏幕','home'],
   ['writePeq','导出 Equalizer APO 文本','save'],['jsonPeq','导出完整参数 JSON','save'],['flatPeq','重置全部频段','rewind']]);
  case 'toneLibrary':return tray('载入到草稿',[
   ...cfg.tonePresets.map((p,i)=>['customTone:'+i,p.name,'save']),...toneDefaults.map(([name],i)=>['demoTone:'+i,name,'eq']),['choosePeq','导入文件','import']]);
  case 'customTone':return tray(cfg.tonePresets[arg].name,[['useTone:'+arg,'载入草稿','curve'],['trashTone:'+arg,'删除预设','minusCircle']]);
  case 'stereoTrim4':return tray('分声道预放大 · 叠加到总增益',[
   ...['左','右'].map((label,i)=>['precise:trim'+(i?'R':'L'),label+'声道　'+toneFmt(s.draft.stereoTrim?.[i]||0)+' dB','sliders']),
   ['clearStereo4','还原到 0 dB','rewind']]);
  case 'bandCount4':{
   const n=s.draft.bands.length;
   return tray('频段数量 · 10 至 30 段',[
   ...(n<maxBands4?[['moreBands4:'+(n+1),'增加一个频段','plus']]:[]),
   ...(n>10?[['cutBands4:'+(n-1),'移除最后一段','minusCircle']]:[]),
   ...[10,15,20,24,30].map(x=>[(n>x?'cutBands4:':'moreBands4:')+x,x+' 段','',n===x])])
  }
  case 'cutBands4':return tray('移除第 '+(+arg+1)+' 至 '+s.draft.bands.length+' 段？',[['close','取消','close'],['moreBands4:'+arg,'移除频段','minusCircle']]);
  case 'flatPeq':return tray('重置 '+s.draft.bands.length+' 段参数？',[['close','取消','close'],['doFlat','重置草稿为平直','rewind']]);
  case 'leaveTone':return tray('应用本次修改？',[['applyExit','应用并返回','tick'],['revertExit','放弃更改','rewind'],['close','继续编辑','curve']]);
  case 'saveTone':return `<div class="veil" data-act="close"></div><div class="tray tuneTray" data-touch="tray"><div class="trayH"><strong>命名参数预设</strong>${cmd('close','关闭','close',20)}</div><input id="peqName" type="text" maxlength="28" value="我的预设 ${cfg.tonePresets.length+1}" aria-label="名称"/><button class="doneTune" data-act="saveTName">保存</button></div>`;
  case 'precise':return precisePanel(arg);
  case 'bandList':return bandPicker4(s);
  case 'filterKind':return tray('滤波器类型',Object.entries(bandKinds).map(([k,label])=>['kind:'+k,label+' · '+k,'',k===s.draft.bands[s.which].type]));
  case 'bandChannel':return tray('频段 '+pad(s.which+1)+' 的声道',sides.map((v,i)=>['setCh:'+i,v,'',s.draft.bands[s.which].ch===i]));
 }
 return ''
}
export function saveBlob(name,text,type='text/plain'){
 const f=new Blob([text],{type:type+';charset=utf-8'}),url=URL.createObjectURL(f),a=document.createElement('a');
 a.href=url;a.download=name;document.body.append(a);a.click();a.remove();setTimeout(()=>URL.revokeObjectURL(url),6000)
}
export function toneText(p){
 const lines=['# R3 · parametric EQ',p.trim==null?'# Preamp mode auto':'# Preamp mode manual','Preamp: '+toneFmt(preTrim(p))+' dB'];let ch=0;
 if(p.stereoTrim)lines.push('Channel: L','Preamp: '+toneFmt(p.stereoTrim[0],2)+' dB','Channel: R','Preamp: '+toneFmt(p.stereoTrim[1],2)+' dB','Channel: ALL');
 p.bands.forEach((b,i)=>{
  if(b.ch!==ch){ch=b.ch;lines.push('Channel: '+['ALL','L','R'][ch])}
  lines.push(`Filter ${i+1}: ${b.on?'ON':'OFF'} ${b.type} Fc ${b.f} Hz Gain ${toneFmt(b.g,2)} dB Q ${b.q.toFixed(3)}`)
 });
 if(ch)lines.push('Channel: ALL');return lines.join('\r\n')+'\r\n'
}
export function parseToneFile(text){
 if(text.trim().startsWith('{'))return normalizeTone(JSON.parse(text));
 const p={trim:null,bands:[]};let ch=0,auto=false;
 for(const l of text.split(/\r?\n/)){
  const t=l.trim();if(/^# Preamp mode auto/i.test(t))auto=true;
  if(!t||/^[#;]/.test(t))continue;
  let m=t.match(/^channel:\s*(ALL|L\s+R|L|R)$/i);
  if(m){ch=({L:1,R:2})[m[1].toUpperCase()]||0;continue}
  m=t.match(/^preamp\s*:\s*([+-]?[0-9.,]+)\s*dB/i);
  if(m){
   const v=Number(m[1].replace(',','.'));
   if(ch){p.stereoTrim??=[0,0];p.stereoTrim[ch-1]=v;p.trim??=0}else p.trim=v;
   continue
  }
  m=t.match(/^Filter\s*\d*\s*:\s*(ON|OFF)\s+(PK|LS|HS|LSC|HSC)\s+Fc\s+([\d.,]+)\s+Hz\s+Gain\s+([+-]?[\d.,]+)\s+dB(?:\s+Q\s+([\d.,]+))?\s*$/i);
  if(/^Filter\s*\d*\s*:\s*(?:(?:(?:ON|OFF)\s+)?None\b|OFF\s*$)/i.test(t)){p.bands.push({...spareBand4(p.bands.length),ch,on:false});continue}
  if(!m)throw Error('Unrecognized filter');
  const number=x=>Number(x.replace(',','.'));
  p.bands.push({on:m[1].toUpperCase()==='ON',ch,type:m[2].toUpperCase().slice(0,2),f:number(m[3]),g:number(m[4]),q:number(m[5]||'1.41')})
 }
 if(auto)p.trim=null;
 return normalizeTone(p)
}
export async function readPreset(file){
 if(file.size>128*1024){toast('参数文件过大');return}
 const s=scene();if(s.id!=='studio')return;
 try{
   const result=parseToneFile(await readTextFile(file));if(scene()!==s)return;
   delete s.bankName4;s.draft=result;s.which=0;s.monitor=false;paint();updateSound();toast('已载入草稿，应用后生效')
 }catch{toast('请检查频段格式和范围，最多 30 段',null,2900)}
}
export function commitTone(s){
 if(s.fromVoice){cfg.voicingOn=false;delete s.fromVoice}
 cfg.peq=cloneTone(s.draft);cfg.peqOn=true;cfg.eqOn=false;if(s.bankName4&&s.bankName4===cfg.tonePresets.find(item=>item.name===s.bankName4)?.name){cfg.tonePresets.find(item=>item.name===s.bankName4).profile=cloneTone(cfg.peq)}s.monitor=false;savePrefs();updateSound()
}
export function toneAction(k,arg,shade){
 const s=scene(),b=s.draft?.bands?.[s.which];
 switch(k){
  case 'cutBands4':openLayer(k,+arg);return true;
  case 'moreBands4':{
    const target=constrain(+arg,10,maxBands4);
    s.which=target>s.draft.bands.length?s.draft.bands.length:Math.min(s.which,target-1);
    resizeTone4(s.draft,target);break
  }
  case 'clearStereo4':delete s.draft.stereoTrim;break;
  case 'stereoTrim4':case 'bandCount4':case 'toneMenu':case 'toneLibrary':case 'bandList':case 'flatPeq':case 'bandChannel':case 'filterKind':openLayer(k);return true;
  case 'precise':if(arg==='q'&&b.type!=='PK'){toast('仅峰值滤波器可调 Q 值');return true}openLayer(k,arg);el('valTone').focus({preventScroll:true});el('valTone').select();return true;
  case 'trimAuto':s.draft.trim=null;break;
  case 'prevBand':case 'nextBand':s.which=(s.which+s.draft.bands.length+(k==='nextBand'?1:-1))%s.draft.bands.length;break;
  case 'jumpBand':s.which=+arg;break;
  case 'bandOff':b.on=!b.on;break;
  case 'kind':b.type=arg;break;
  case 'setCh':b.ch=+arg;break;
  case 'toneToggle':cfg.peqOn=!cfg.peqOn;if(cfg.peqOn)cfg.eqOn=false;s.monitor=false;savePrefs();break;
  case 'toneApply':commitTone(s);paint();toast('已应用到'+(cfg.perOutput?' '+outputName():'通用配置'));return true;
  case 'applyExit':case 'revertExit':if(k==='applyExit')commitTone(s);s.monitor=false;s.draft=cloneTone(cfg.peq);updateSound();back();return true;
  case 'monitor':s.monitor=!s.monitor;break;
  case 'saveTone':openLayer('saveTone');el('peqName').focus();el('peqName').select();return true;
  case 'customTone':openLayer(k,+arg);return true;
  case 'demoTone':delete s.bankName4;s.draft=seedParam(toneDefaults[+arg][1]);s.which=6;break;
  case 'useTone':delete s.bankName4;s.draft=cloneTone(cfg.tonePresets[+arg].profile);s.which=0;break;
  case 'trashTone':{
   const old=cfg.tonePresets.splice(+arg,1);savePrefs();toast('已删除预设',()=>{cfg.tonePresets.splice(+arg,0,...old);savePrefs()});return true}
  case 'choosePeq':el('eqFile').click();return true;
  case 'writePeq':saveBlob('R3-EQ.txt',toneText(s.draft));return true;
  case 'jsonPeq':saveBlob('R3-EQ.json',JSON.stringify(s.draft,null,2),'application/json');return true;
  case 'doFlat':s.draft=resizeTone4(seedParam(),s.draft.bands.length);s.which=4;break;
  default:return false
 }
 updateSound();paint();return true
}

if(!cfg.peq)cfg.peq=seedParam();
cfg.peqOn=!!cfg.peqOn;
if(!cfg.tonePresets)cfg.tonePresets=[];
routes.studio=toneStudio;

