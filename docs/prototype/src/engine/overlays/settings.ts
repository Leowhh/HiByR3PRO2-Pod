/**
 * overlays/settings.ts
 * 由 legacy/index.html 拆分：原行 5628-5716
 */
import { tap } from '@/engine/core/actions';
import { updateSound } from '@/engine/core/audio-engine';
import { restoreData } from '@/engine/core/data-port';
import { el, fire, screen } from '@/engine/core/dom';
import { importFiles } from '@/engine/core/files';
import { cancelBlend } from '@/engine/core/media-deck';
import { keep, recall } from '@/engine/core/persistence';
import { askShut4 } from '@/engine/core/power';
import { outputChoices, removeJack } from '@/engine/core/pro-settings';
import { readPreset } from '@/engine/core/tone';
import { library } from '@/engine/data/demo-library';
import { behind } from '@/engine/data/home-widgets';
import { options, ownWall, setOwnWall } from '@/engine/data/options';
import { openLayer } from '@/engine/overlays/layer';
import { tray } from '@/engine/overlays/quick';
import { cfg, current, state } from '@/engine/state/store';
import { showGuide } from '@/engine/ui/guide';
import { toast } from '@/engine/ui/kit';
import { navigate } from '@/engine/ui/nav';
import { currentPref, updateQuery } from '@/engine/ui/prefs';
import { paint, routes } from '@/engine/ui/render';
import { savePoint, savePrefs } from '@/engine/core/save';

export function lockBackground(){
 return cfg.lockPaper===0?behind():cfg.lockPaper===3?behind(2):`<div class="behind" style="background:${cfg.lockPaper===2?'#27282c':(['#19314d','#463337','#144c63','#742e26','#463a13','#114035','#702d46','#5e3725','#223442'][current().art]||'#233d52')}"></div>`
}

export function settingsLayer(which,arg){

 if(which==='choices'){
  const r=currentPref(arg),labels=options[arg];
  return tray(r?.label||'选择',labels.map((name,i)=>['prefOpt:'+arg+','+i,name,'',cfg[arg]===i]))
 }
 if(which==='deskOptions')return tray('编辑主屏幕',[['deskAdd','添加应用或组件','plus'],['deskStyle','保存并更换壁纸','brush'],['factoryDesk','恢复默认布局','rewind'],['deskCancel','放弃本次修改','close']]);
 if(which==='factoryDesk')return tray('恢复默认主屏布局？',[['doFactory','恢复布局，保留音乐和收藏','rewind'],['close','取消','close']]);
 if(which==='output')return outputChoices();
 return null
}
export function preferenceAction(k,arg,shade){

 if(!arg&&Object.hasOwn(routes,k)&&!['bt','now','group','library','home','search','connection','shelf','info','settings','queue','lyrics','local','favorites','marks','eq','clock','sleep'].includes(k)){
   navigate(k);return true
 }
 switch(k){
  case 'kw':updateQuery(arg);if(!arg)el('settingQ')?.focus();break;
  case 'prefHit':{
   const [id,reveal]=arg.split('|');
   if(['sleep','speed','mode'].includes(reveal)){tap(reveal);break}
   if(id==='settings'||id==='playPrefs'||['usb','led','battery','batteryUsage','quickPrefs','saver','voicing','graphic','spatial','dsd','dac','playUI','playFlow','sound','levels','eqOpen4','general4','clockZones','bt','net','style','lockPrefs','channel4','about','scan4','local','usbStatus','storageInfo','powerInfo','screenInfo','deviceInfo','dacRead','wirelessShare','sleepInfo','boardHealth'].includes(reveal)){tap(reveal);break}
   navigate(id,{reveal});break}
  case 'prefPick':openLayer('choices',arg);break;
  case 'prefOpt':{
   let [key,v]=arg.split(',');v=Number(v);
   if(!Object.hasOwn(options,key)||!options[key][v])break;
   cfg[key]=v; fire('option',key,v);
   if(key==='albumView')state.albumMode=v===1?'list':'grid';
   if(key==='crossfeed'||key==='gainMode'||key==='rg')updateSound();
   if(key==='gap')cancelBlend();
   if(key==='resumeMode')savePoint();
   if(key==='paper'&&v===4&&!ownWall){cfg.paper=0;el('wallFile').click()}
   if(key==='nameRule'||key==='yearOrder'||key==='flowStyle')state.groupItems=[];
   savePrefs();paint();break}
  case 'prefFlag':{
   if(arg==='perOutput'){tap('peroutput');break}
   if(arg==='showDemo'&&cfg.showDemo&&!library.some(t=>!t.demo)){toast('先导入自己的音乐');break}
   cfg[arg]=!cfg[arg]; fire('option',arg,cfg[arg]);
   if(arg==='mono'||arg==='perOutput')updateSound();
   savePrefs();paint();break}
  case 'tips':showGuide();break;
  case 'powerPanel':askShut4();break;

  case 'paper':if(+arg===4&&!ownWall)el('wallFile').click();else{cfg.paper=+arg;savePrefs();paint()}break;
  case 'previewLock':state.locked=true;state.off=false;paint();break;
  case 'wallFile':case 'folderImport':case 'importData':el(k).click();break;

  case 'detach':removeJack();break;
  default:return false
 }
 return true
}
export function newPicker(id,accept,folder=false){
 const input=document.createElement('input');input.id=id;input.type='file';input.accept=accept;input.hidden=true;
 if(folder){input.webkitdirectory=true;input.multiple=true}
 document.body.append(input);
 input.onchange=()=>{
   const files=[...input.files];input.value='';
   if(!files.length)return;
   Promise.resolve().then(()=>receiveFile(id,files)).catch(()=>toast('无法读取，请检查文件格式'))
 };
}

export async function receiveFile(id,files){
 const file=files[0];
 if(id==='audiobookFile')return importFiles(files,id.slice(0,-4));
 if(id==='folderImport')return importFiles(files);

 if(id==='eqFile')return readPreset(file);
 if(id==='importData')return restoreData(file);

 if(file.size>20*1024*1024){toast('请选择 20 MB 以内的图片');return}
 const img=new Image();img.src=URL.createObjectURL(file);
 try{
   await img.decode();
   const cv=document.createElement('canvas');cv.width=640;cv.height=960;
   const k=Math.max(640/img.width,960/img.height),w=img.width*k,h=img.height*k;
   cv.getContext('2d').drawImage(img,(640-w)/2,(960-h)/2,w,h);
   setOwnWall(cv.toDataURL('image/jpeg',.85));keep('ownWall',ownWall);
   screen.style.setProperty('--ownpic','url('+ownWall+')');cfg.paper=4;savePrefs();paint();toast(recall('ownWall')===ownWall?'已设为主屏壁纸':'仅本次预览')
 }finally{URL.revokeObjectURL(img.src)}
}

newPicker('wallFile','image/png,image/jpeg,image/webp,image/heic');
newPicker('folderImport','',true);
newPicker('importData','.json,.tsv,.1');
newPicker('eqFile','.txt,.json,.eq,.peq');

