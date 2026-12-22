/**
 * core/artwork.ts
 * 由 legacy/index.html 拆分：原行 8248-8348
 */
import { tap } from '@/engine/core/actions';
import { albumKey4 } from '@/engine/core/album-deck';
import { $, esc, on, pages, screen } from '@/engine/core/dom';
import { toggle } from '@/engine/core/playback';
import { byId } from '@/engine/data/demo-library';
import { icon } from '@/engine/data/icons';
import { artTones } from '@/engine/screens/now';
import { cfg, current, isFavorite, scene, state, view } from '@/engine/state/store';
import { declare, fileInput4, persist4, register } from '@/engine/ui/extensions';
import { entries } from '@/engine/ui/guide';
import { cmd, cover, playBtn, toast } from '@/engine/ui/kit';
import { back } from '@/engine/ui/nav';
import { paint } from '@/engine/ui/render';

// Custom album art is scoped to the active local session.
export const artwork4={pictures:new Map(),failed:new Map(),tested:new Set()};
// Keep other sources until decode succeeds. A JPEG signature alone is not proof of usable artwork.
export function matchArt7(t,same,album=[]){
 if(!same&&!album.length)return;
 const prev=t.localPictures7||{embedded:t.pic,album:[]};
 const sources={embedded:prev.embedded,same:same||prev.same,album:album.length?album:prev.album};
 t.localPictures7=sources;
 t.pic=sources.same||sources.embedded||sources.album[0]
}
export function usableArt4(t){
 if(!t?.id)return t;
 const key=albumKey4(t),sample=cfg.artOverrides4[key],pic=artwork4.pictures.get(key);
 if(pic&&!artwork4.failed.has(pic))return {...t,pic};
 if(Number.isInteger(sample))return {...t,pic:null,art:sample};
 if(artwork4.failed.has(t.pic)){
  const sources=t.localPictures7;
  const next=sources&&[sources.embedded,...sources.album].find(url=>url&&!artwork4.failed.has(url));
  return {...t,pic:next||null,art:null}
 }
 return t
}
export function failPicture4(name,why,url=''){
 if(url)artwork4.failed.set(url,{name,why});
}
export async function validateArt4(url){
 const image=new Image();image.src=url;let timer;
 try{
  await Promise.race([image.decode(),new Promise((_,reject)=>timer=setTimeout(()=>reject(Error('timeout')),10000))]);
  if(!image.naturalWidth||image.naturalWidth*image.naturalHeight>54000000)throw Error('size');
  return true
 }catch{return false}finally{clearTimeout(timer)}
}
export const artPending7=new Map();
export let artJobs7=0,artRefresh7=0;
export function checkArt7(){
 while(artJobs7<3&&artPending7.size){
  const [url,label]=artPending7.entries().next().value;
  artPending7.delete(url);artJobs7++;
  validateArt4(url).then(ok=>{
   if(ok||artwork4.failed.has(url))return;
   failPicture4(label,'无法解码、超时或分辨率过大',url);
   if(!artRefresh7)artRefresh7=setTimeout(()=>{
    artRefresh7=0;if(!state.off)paint()
   },42)
  }).finally(()=>{artJobs7--;checkArt7()})
 }
}
export function monitorArt4(t){
 if(!t?.pic||artwork4.tested.has(t.pic))return;
 artwork4.tested.add(t.pic);artPending7.set(t.pic,t.path||t.album||'本地封面');
 checkArt7()
}
export function defaultArt7(t){
 const shown=usableArt4(t);
 return !(shown?.pic&&!artwork4.failed.has(shown.pic))&&!(Number.isInteger(shown?.art)&&shown.art>=0&&shown.art<=8)
}
export function activeArt4(){return byId.get(scene().track)||current()}

export function clearCustomArt4(k){
 const prev=artwork4.pictures.get(k);if(prev)URL.revokeObjectURL(prev);
 artwork4.pictures.delete(k);delete cfg.artOverrides4[k]
}

export function heartIcon4(id){return icon(isFavorite(id)?'heartOn':'heart',24)}
export function artHue4(t){
 const u=usableArt4(t);return artTones.get(u.pic)||['#384656','#524949','#155678','#74342a','#926033','#216147','#613856','#6a4936','#355160'][u.art]||'#273c57'
}
export function artScreen4(){
 const t=current(),pic=usableArt4(t);
 return `<div class="framed4" style="--tone-bg:${artHue4(t)}"><button class="artCard4" aria-label="显示歌曲名" data-act="artLabels4" data-touch="sleeves">${pic.pic?`<img alt="" src="${esc(pic.pic)}">`:cover(t)}</button>
 <div class="artCaption4"><button data-act="now"><strong class="oneLine">${esc(t.title)}</strong><small class="oneLine">${esc(t.artist)}</small></button>${playBtn('vPlay4')}</div>
 ${cmd('back','退出全屏','shrink',21,'artClose4')}</div>`
}
export function fadeCaption4(){
 const box=$('.page:last-child .framed4',pages);if(!box)return;
 box.classList.remove('faded4');clearTimeout(box.timeout4);box.timeout4=setTimeout(()=>box.classList.add('faded4'),2400)
}

on('render',()=>{if(view()==='now'||view()==='artView')monitorArt4(usableArt4(current()))});
fileInput4('chooseLocalPic4','image/jpeg,image/png,image/webp',false,async([f])=>{
 const target=activeArt4(),key=albumKey4(target),pic=URL.createObjectURL(f);
 if(f.size>12*1024*1024||!await validateArt4(pic)){
  URL.revokeObjectURL(pic);failPicture4(f.name,'文件过大或无法解码');toast('封面未更改，请选较小的图片');return
 }
 if(target!==activeArt4()){URL.revokeObjectURL(pic);toast('歌曲已变更，请重新选择');return}
 clearCustomArt4(key);artwork4.pictures.set(key,pic);persist4('已设为专辑封面')
});
register('restoreArt4',()=>{clearCustomArt4(albumKey4(activeArt4()));persist4('已还原封面')});
cfg.layout=cfg.layout===1?1:0;
declare('artView','全屏封面',['now'],'播放与音效','轻点短暂显示曲目信息，横滑切歌，下滑返回。','expand',artScreen4);
on('hold',b=>{
 if(view()==='now'&&b?.closest('.record.at1,.flatCover')){tap('artView');return true}
});
register('artLabels4',fadeCaption4);
on('render',node=>{
 screen.classList.toggle('borderless4',view()==='artView');
 if(view()==='now')node.classList.toggle('longTrack4',current().len>=600);
 if(view()==='artView')fadeCaption4()
});

