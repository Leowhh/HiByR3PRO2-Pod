/**
 * core/tone-banks.ts
 * 由 legacy/index.html 拆分：原行 7411-7475
 */
import { updateSound } from '@/engine/core/audio-engine';
import { $, constrain, on, screen } from '@/engine/core/dom';
import { balanceLabel5 } from '@/engine/core/routing';
import { cloneTone, preTrim, seedParam, toneFmt, toneResponse, toneText } from '@/engine/core/tone';
import { icon } from '@/engine/data/icons';
import { bands, presets, toneDefaults } from '@/engine/data/tone-presets';
import { selectEq4 } from '@/engine/screens/eq-bank';
import { cfg } from '@/engine/state/store';
import { addActions, declare, featurePage, flag4, line4, persist4, popup4, slug4 } from '@/engine/ui/extensions';
import { entries } from '@/engine/ui/guide';
import { playBtn, tuneName } from '@/engine/ui/kit';
import { category } from '@/engine/ui/prefs';
import { slider } from '@/engine/ui/rows';
import { savePrefs } from '@/engine/core/save';

// Upgrade a legacy three-band profile once. Keep its actual filter shapes.
export function migrateTone5(p){
 if(!p)return;
 if(p.lowOn4&&p.bass4?.length===3){
  const t=seedParam();
  t.bands.forEach((b,i)=>{b.on=i<3;if(b.on)Object.assign(b,{f:[160,950,5500][i],g:p.bass4[i],q:.74,type:['LS','PK','HS'][i]})});
  p.peq=t;p.peqOn=true;p.eqOn=false;
 }
 delete p.lowOn4;delete p.bass4
}

export const studioStock4=[...toneDefaults,...Object.entries(presets).filter(([k])=>!toneDefaults.find(t=>t[0]===k)).map(([k,a])=>[k,a.flatMap((n,i)=>[n,(n+(a[i+1]??n))/2])])];
export function currentBank4(){
 if(!cfg.peqOn)return cfg.eqOn?'五段 · '+tuneName():'关闭';
 const is=p=>JSON.stringify(p)===JSON.stringify(cfg.peq);
 return cfg.tonePresets.find(r=>is(r.profile))?.name||studioStock4.find(r=>is(seedParam(r[1])))?.[0]||'参数均衡'
}

export function playProfile4(p){
 cfg.peq=cloneTone(p);cfg.peqOn=true;cfg.eqOn=false;
 updateSound();persist4('已应用 · '+currentBank4())
}
export function stock4(){
 popup4('选择预设',[...cfg.tonePresets.map((t,i)=>['bankNow4:'+i,t.name,'save',currentBank4()===t.name]),...studioStock4.map(([n],i)=>['stockNow4:'+i,n,'curve',currentBank4()===n]),['eqBank4','预设管理','sliders']])
}

export function makeZip4(files){
 // UTF-8, stored entries. Each record carries its own CRC. Do not mutate the selected originals.
 const crc=data=>{let n=-1;for(const b of data){n^=b;for(let j=0;j<8;j++)n=(n>>>1)^((n&1)?0xedb88320:0)}return (n^-1)>>>0};
 const header=(...xs)=>new Uint8Array(xs.flatMap(x=>[x&255,(x>>8)&255])),u=x=>[x,x>>>16],enc=new TextEncoder();
 const packed=[],records=[];let offset=0,directory=0;
 for(const [name,text] of files){
  const a=enc.encode(name),data=enc.encode(text),fields=[20,2048,0,0,33,...u(crc(data)),...u(data.length),...u(data.length),a.length,0];
  const entry=header(0x4b50,0x0403,...fields),central=header(0x4b50,0x0201,20,...fields,0,0,0,0,0,...u(offset));
  packed.push(entry,a,data);records.push(central,a);offset+=entry.length+a.length+data.length;directory+=central.length+a.length
 }
 return new Blob([...packed,...records,header(0x4b50,0x0605,0,0,files.length,files.length,...u(directory),...u(offset),0)],{type:'application/zip'})
}
export function bankZip4(){
 const taken=new Set();
 return makeZip4(cfg.tonePresets.map(({name,profile})=>{
  let stem=slug4(name).replace(/^\.+/,'').trim()||'EQ',s=stem,n=1;
  while(taken.has(s.toLowerCase()))s=stem+' '+(++n);taken.add(s.toLowerCase());
  return ['EQ/'+s+'.txt',toneText(profile)]
 }))
}
export function chartMini4(p){
 const r=toneResponse(p);
 return `<div class="chartMini4"><svg viewBox="0 0 280 74"><path d="M0 37h280 M70 0v74 M140 0v74 M210 0v74" stroke="currentColor" opacity=".15"/>${r.curves.map((arr,j)=>`<polyline points="${Array.from(arr,(v,i)=>(i*280/(arr.length-1)).toFixed(1)+','+(37-constrain(v,-16,16)*2.2).toFixed(1)).join(' ')}" fill="none" stroke-width="2" stroke="${j?'var(--accent)':'#46adc8'}"/>`).join('')}</svg>
 <div>${[44100,48000].map(h=>`<span>${h/1000} kHz · ${toneFmt(preTrim(p,toneResponse(p,h).peak))} dB</span>`).join('')}</div></div>`
}

migrateTone5(cfg);
for(const p of Object.values(cfg.outputEq))migrateTone5(p);
on('option',k=>{if(k==='swap4')updateSound()});
declare('channel4','声道平衡',['settings','sound'],'声音与输出','声道互换、单声道和精细衰减。','phones',()=>featurePage('声道平衡',
 category('平衡',slider('lrTrim4','左右平衡','phones',cfg.matchLevel4,-12,12).replace('type="range"','type="range" step=".5"')+line4('trimZero4','恢复居中','',icon('rewind',18)), '每格 0.5 dB，只降低另一侧音量。')+
 category('声道',flag4('mono','单声道')+(cfg.mono?'':flag4('swap4','交换左右声道'))),playBtn('studioPlay')));
screen.addEventListener('input',e=>{
 const n=e.target,k=n.dataset.slider;if(!k)return;
 if(k==='lrTrim4'){cfg.matchLevel4=+n.value;n.parentElement.querySelector('[data-val]').textContent=balanceLabel5(n.value)}
 else return;
 savePrefs();updateSound()
});
addActions({
 whichEq4:n=>selectEq4(+n+1),stock4,
 stockNow4:i=>playProfile4(seedParam(studioStock4[i][1])),bankNow4:i=>playProfile4(cfg.tonePresets[i].profile),
 trimZero4:()=>{cfg.matchLevel4=0;updateSound();persist4()}
});

