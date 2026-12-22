/**
 * screens/eq-bank.ts
 * 由 legacy/index.html 拆分：原行 7476-7584
 */
import { $, constrain, el, on, pad } from '@/engine/core/dom';
import { importing, readTextFile } from '@/engine/core/files';
import { localZip4 } from '@/engine/core/local-tags';
import { saved } from '@/engine/core/persistence';
import { bankZip4, chartMini4, currentBank4 } from '@/engine/core/tone-banks';
import { cloneTone, commitTone, formatHz, parseToneFile, saveBlob, sides, toneDirty, toneFmt } from '@/engine/core/tone';
import { icon } from '@/engine/data/icons';
import { bands } from '@/engine/data/tone-presets';
import { row } from '@/engine/screens/library';
import { keys } from '@/engine/stage/index';
import { cfg, current, scene, state, view } from '@/engine/state/store';
import { addActions, ask4, button4, chip4, declare, featurePage, fileInput4, hint4, input4, line4, norm4, note4, panel4, persist4, popup4, register, rejoin4, resetTop, section4, tabs4 } from '@/engine/ui/extensions';
import { cmd, toast } from '@/engine/ui/kit';
import { back, navigate, remember } from '@/engine/ui/nav';
import { category } from '@/engine/ui/prefs';
import { paint, routes } from '@/engine/ui/render';
import { savePrefs } from '@/engine/core/save';

export function bankDraft4(){return state.stack.findLast(s=>s.id==='studio'&&s.draft)?.draft||cfg.peq}
export let eqFiles4=[];

export function bankName4(index=-1){
 const bag=cfg.tonePresets,item=bag[index],p=cloneTone(bankDraft4());
 input4(item?'重命名预设':'保存当前参数','输入名称',item?.name||'我的预设 '+(bag.length+1),name=>{
  if(!name)return toast('请输入名称');
  const conflict=bag.find(t=>norm4(t.name)===norm4(name)&&t!==item);
  if(item&&conflict)return toast('已有同名预设');
  if(conflict)return ask4('替换同名预设？',name,'替换',()=>{conflict.profile=p;persist4('已替换')});
  if(item)item.name=name;else bag.unshift({name,profile:p});persist4('已保存')
 },128);
 const input=el('form4');input.setSelectionRange(input.value.length,input.value.length)
}
export function editBank4(i,overwrite){
 const item=cfg.tonePresets[i];if(!item)return;
 const s=state.stack.findLast(t=>t.id==='studio');
 if(s&&toneDirty(s)&&!overwrite)return ask4('替换当前草稿？','未应用的调整将丢失。','载入',()=>editBank4(i,true));
 const draft={draft:cloneTone(item.profile),which:0,monitor:false,bankName4:item.name};
 if(s)rejoin4('studio',draft);else navigate('studio',draft);toast('应用后更新此预设')
}
export async function importGroup4(all){
 const s=scene(),rows=all==='all'?eqFiles4.slice(s.offset4||0,(s.offset4||0)+128):[eqFiles4[+all]];
 let saved=0,existing=0,failed=0;
 if(s.importing)return;s.importing=true;
 try{
  for(const row of rows){
   try{
    if(!row||row.size>131072)throw Error('skip');
    const name=row.name.replace(/\.[^.]+$/,'').slice(0,128);
    if(cfg.tonePresets.some(k=>norm4(k.name)===norm4(name))){existing++;continue}
    const profile=parseToneFile(await row.read());profile.trim=null;
    cfg.tonePresets.push({name,profile});saved++
   }catch{failed++}
  }
 }finally{s.importing=false}
 s.report=`保存 ${saved}　已有 ${existing}　失败 ${failed}`;
 savePrefs();if(scene()===s)resetTop()
}

// The response plot belongs to the scrolling list; every band keeps its channel and bypass state.
export function bandPicker4(s){
 const p=s.draft;
 const row=(action,text,last,current=false)=>`<button data-act="${action}" class="${current?'hot':''}"><span>${text}</span><small>${last}</small>${icon(current?'tick':'right',16)}</button>`;
 const rows=p.bands.map((b,i)=>row('jumpBand:'+i,`${pad(i+1)}　${formatHz(b.f)} Hz`,sides[b.ch]+'　'+(b.on?toneFmt(b.g)+' dB':'旁路'),i===s.which)).join('');
 return panel4('bands4','选择频段 · '+p.bands.length+' 段',chartMini4(p)+row('bandCount4','调整频段数量',p.bands.length+' 段')+rows,'bandPanel4')
}

export const eqPages4=[null,'eq','studio','graphic'];
export function eqHeader4(current,right){
 return `<div class="bar eqHeader4" aria-label="均衡器">${cmd('back','返回','back',23)}${tabs4('whichEq4',['五段','参数','十段'],current-1)}${right}</div>`
}
export function selectEq4(idx){
 const page=eqPages4[+idx];
 if(!page||page===view())return;
 if(toneDirty()){
  popup4('应用参数均衡的更改？',[
   ['eqApplySwitch4:'+idx,'应用并切换','tick'],
   ['eqDropSwitch4:'+idx,'放弃更改','rewind'],['close','继续编辑','curve']
  ]);
  return
 }
 remember();state.stack[state.stack.length-1]={id:page};paint('fade',true)
}

declare('eqBank4','参数预设',['settings','sound'],'声音与输出','批量导入和导出 APO 文本，编辑已保存的预设。','save',()=>{
 const s=scene(),p=bankDraft4(),list=cfg.tonePresets;
 return featurePage('参数预设',chartMini4(p)+section4(
 line4('bankSave4','保存当前参数',p.trim==null?'自动预放大':toneFmt(p.trim)+' dB',chip4('plus',7))+
 line4('stock4','选择预设',currentBank4(),chip4('curve',5)))+
 category('预设文件',line4('eqImport4','批量导入','选择 TXT、JSON 或 ZIP',chip4('import',3))+line4('bankZip4','导出全部预设','打包 '+list.length+' 个文本文件',chip4('down4',0))+(eqFiles4.length?line4('eqFilesPage4','最近选择的文件',eqFiles4.length+' 项'):''))
 +category('已保存 · '+list.length,list.length?list.map((t,i)=>line4('bankItem4:'+i,t.name,(t.profile.trim==null?'自动':toneFmt(t.profile.trim)+' dB')+' · '+t.profile.bands.filter(b=>b.on).length+' 段',icon('curve',18),icon('more',21),'runName4')).join(''):hint4('保存当前参数或从文件导入。'))
 )
});
fileInput4('eqImport4','.txt,.eq,.peq,.json,.zip',true,async files=>{
 const picked=[];
 for(const f of files){
  if(f.name.startsWith('.'))continue;
  if(/\.zip$/i.test(f.name)){
   const zip=await localZip4(f);
   for(const key of zip.keys){
    const name=key.split('/').pop();
    if(!name.startsWith('.')&&/\.(txt|eq|peq|json)$/i.test(name))picked.push({name,read:()=>zip(key,131072)})
   }
  }else picked.push({name:f.name,read:()=>readTextFile(f),size:f.size})
 }
 eqFiles4=picked.sort((a,b)=>a.name.localeCompare(b.name,'zh-Hans',{numeric:true}));
 if(!picked.length)return toast('没有可用的预设文件');
 navigate('eqFilesPage4')
});
routes.eqFilesPage4=()=>{
 const s=scene();s.offset4=constrain(s.offset4||0,0,Math.floor(Math.max(0,eqFiles4.length-1)/128)*128);
 const start=s.offset4,files=eqFiles4.slice(start,start+128);
 return featurePage('导入预设',(s.report?note4(s.report):'')+section4(line4('groupPreset4:all','全部导入','本页 '+files.length+' 项 · 自动预放大',chip4('import',7))+files.map((r,i)=>line4('groupPreset4:'+(i+start),r.name,'',icon('curve',18),icon('plus',17),'runName4')).join(''))+
 (eqFiles4.length>128?`<div class="twin4">${button4('filesNext4:-1','上一页')}${button4('filesNext4:1','下一页')}</div>`:''))
};
addActions({
 bankItem4:i=>popup4(cfg.tonePresets[i].name,[['bankNow4:'+i,'应用','tick'],['editBank4:'+i,'编辑参数','sliders'],['renameBank4:'+i,'重命名','edit'],['replaceBank4:'+i,'用当前参数替换','save'],['removeBank4:'+i,'删除预设','minusCircle']]),
 bankSave4:()=>bankName4(),renameBank4:i=>bankName4(+i),editBank4:i=>editBank4(i),
 replaceBank4:i=>ask4('替换此预设？',cfg.tonePresets[i].name,'替换',()=>{cfg.tonePresets[i].profile=cloneTone(bankDraft4());persist4('已替换')}),
 removeBank4:i=>ask4('删除此预设？',cfg.tonePresets[i].name,'删除',()=>{cfg.tonePresets.splice(+i,1);persist4('已删除')}),
 bankZip4:()=>{if(!cfg.tonePresets.length)return toast('请先保存预设');saveBlob('R3-EQ.zip',bankZip4(),'application/zip')},
 groupPreset4:importGroup4,filesNext4:a=>{scene().offset4+=128*(+a);scene().report='';resetTop()}
});
register('eqOpen4',()=>navigate(cfg.graphicOn?'graphic':cfg.peqOn?'studio':'eq'));
register('eqApplySwitch4',idx=>{commitTone(scene());selectEq4(idx)});
register('eqDropSwitch4',idx=>{scene().draft=cloneTone(cfg.peq);selectEq4(idx)});

