/**
 * core/saver.ts
 * 由 legacy/index.html 拆分：原行 11202-11299
 */
import { lastUse, signalUse } from '@/engine/core/device-tick';
import { $, el, esc, on, pages, screen, shortTime, statusBar } from '@/engine/core/dom';
import { leaf } from '@/engine/core/files';
import { gesture } from '@/engine/core/gestures';
import { keep, recall, saved } from '@/engine/core/persistence';
import { library } from '@/engine/data/demo-library';
import { icon } from '@/engine/data/icons';
import { options, prefHooks } from '@/engine/data/options';
import { wheel4 } from '@/engine/device/remote';
import { cfg, current, state } from '@/engine/state/store';
import { addActions, ask4, fileInput4, persist4 } from '@/engine/ui/extensions';
import { cover, toast } from '@/engine/ui/kit';

// An album or a local slideshow occupies the last seconds before the display
// goes dark. No brightness, audio or playback timer is changed by the saver.
export const saverScreen=el('saverScreen');
export const chosenSavers=recall('saverPhotos',[]);
export let saverPhotos=Array.isArray(chosenSavers)?chosenSavers.filter(s=>typeof s==='string'&&/^data:image\/jpeg;base64,[A-Za-z0-9+/=]+$/.test(s)).slice(0,16):[];
export let saverTask=0,saverStarted=0,saverPreview=false,saverFrame='';
export function idleArt(i,mode){
 const track=current(),photo=mode===2&&saverPhotos.length?saverPhotos[i%saverPhotos.length]:'';
 if(photo)return `<img class="idlePhoto" alt="" src="${photo}">`;
 const gallery=mode===2&&library.length?library:[],art=gallery.length?gallery[(Math.max(0,gallery.indexOf(track))+i)%gallery.length]:track;
 return cover(art,'idleWash')+cover(art,'idleArt')
}
export function idleContent(i,mode){
 const track=current(),dynamic=mode===2;
 return `<div class="idleScene${dynamic?' rotation':''}">${idleArt(i,mode)}
   <b>${shortTime()}</b>
   ${dynamic?'':`<div class="idleText"><strong class="oneLine" dir="auto">${esc(track.title)}</strong><span class="oneLine" dir="auto">${esc(track.artist)}</span></div>`}
   </div>`
}
export function stopSaver(){
 if(!saverStarted)return;
 saverFrame='';saverStarted=0;saverPreview=false;saverScreen.hidden=true;
 saverScreen.replaceChildren();screen.classList.remove('idleShowing');
 for(const part of [pages,statusBar,el('grip')])part.inert=!!state.overlay||state.locked||state.off
}
export function paintSaver(now,preview=false){
 const mode=cfg.saverMode;if(!mode)return;
 if(!saverStarted){
  saverStarted=now;saverPreview=preview;
  saverScreen.hidden=false;screen.classList.add('idleShowing');
  pages.inert=statusBar.inert=el('grip').inert=true
 }
 const index=mode===2?Math.floor((now-saverStarted)/4000):0;
 const frame=[shortTime(),index,mode,state.cur].join('.');
 if(frame!==saverFrame){
   saverFrame=frame;
   saverScreen.innerHTML=idleContent(index,mode)+(preview||saverPreview?'<small>轻点退出预览</small>':'')
 }
}
export function runSaver(now,off,awake){
 if(!cfg.saverMode||state.off||state.locked||state.overlay||gesture||state.desk||wheel4.embedded||awake||el('help').open||document.activeElement?.matches('input,textarea')){
   stopSaver();return
 }
 if(saverPreview&&now-saverStarted>20000){stopSaver();signalUse();return}
 const since=now-lastUse;
 if(!saverPreview&&since<(off?Math.max(5,off-12):30)*1000){stopSaver();return}
 paintSaver(now)
}

export async function loadSaverPhotos(files){
 const task=++saverTask,photos=[];
 for(const file of files){
  if(photos.length>=16||task!==saverTask)break;
  if(!/\.(png|jpe?g)$/i.test(file.name)||file.size>20*1024*1024)continue;
  const image=new Image(),url=URL.createObjectURL(file);
  try{
    image.src=url;await image.decode();
    const canvas=document.createElement('canvas');canvas.width=320;canvas.height=480;
    const scale=Math.max(320/image.naturalWidth,480/image.naturalHeight);
    const w=image.naturalWidth*scale,h=image.naturalHeight*scale;
    canvas.getContext('2d').drawImage(image,(320-w)/2,(480-h)/2,w,h);
    photos.push(canvas.toDataURL('image/jpeg',.86))
  }catch{}finally{URL.revokeObjectURL(url)}
 }
 if(task!==saverTask)return;
 if(!photos.length){toast('没有可用的 JPG 或 PNG 图片');return}
 saverPhotos=photos;const saved=keep('saverPhotos',photos);cfg.saverMode=2;
 persist4(saved?'已选择 '+photos.length+' 张'+(files.length>photos.length?'，其余已跳过':''):'图片仅在本次预览可用')
}

saverScreen.addEventListener('click',e=>{e.stopPropagation();signalUse();stopSaver()});
saverScreen.addEventListener('wheel',()=>{signalUse();stopSaver()});
document.addEventListener('keydown',e=>{
 if(saverStarted){e.preventDefault();e.stopImmediatePropagation();stopSaver();signalUse()}
},true);
on('sync',stopSaver);
fileInput4('saverFiles','image/jpeg,image/png',true,loadSaverPhotos);
addActions({
 saverPreview:()=>{if(cfg.saverMode)paintSaver(Date.now(),true)},
 saverClear:()=>ask4('移除屏保图片？','只移除网页里的副本，保留原照片。','移除',()=>{
   ++saverTask;saverPhotos=[];keep('saverPhotos',[]);persist4('已改用曲库封面')
 })
});
on('reset4',()=>{++saverTask;stopSaver()});
prefHooks.push((t,{choice,f,block,leaf})=>{
 const enabled=cfg.saverMode>0,slides=cfg.saverMode===2;
 const example=()=>`<button data-act="saverPreview" class="idleSample"><div>${idleArt(0,cfg.saverMode)}</div>
 <span><b>${options.saverMode[cfg.saverMode]}</b><small>${slides?(saverPhotos.length?saverPhotos.length+' 张照片':'轮播曲库封面'):'跟随当前曲目'}</small></span>
 <span>预览 ${icon('expand',16)}</span></button>`;
 t.saver=leaf('屏保',[
   ...(enabled?[block('',[{...f('saverPreview','预览屏保'),custom:example,skipSearch:true}])]:[]),
   block('',[choice('saverMode','屏保样式','屏幕保护 动态封面 专辑封面')],cfg.screenTime?'自动熄屏前短暂显示，轻点屏幕即可返回。':'屏幕常亮时，静置 30 秒后显示。轻点屏幕即可返回。'),
   ...(slides?[block('动态封面',[f('saverFiles',saverPhotos.length?'重新选择照片':'选择照片','photo',4,saverPhotos.length?saverPhotos.length+' 张':''),
    ...(saverPhotos.length?[{...f('saverClear','移除照片','rewind',6),skipSearch:true}]:[])],
    '最多 16 张 JPG 或 PNG，建议 320 × 480。未选择时轮播曲库封面。')]:[]),
   block('',[{...choice('screenTime','自动熄屏'),skipSearch:true}],'开启播放界面常亮后，播放页优先保持显示。')
 ])
});

