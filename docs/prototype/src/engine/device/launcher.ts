/**
 * device/launcher.ts
 * 由 legacy/index.html 拆分：原行 9176-9267
 */
import { note } from '@/engine/core/audio-engine';
import { $, $$, constrain, esc, motion, on, pages, shortTime } from '@/engine/core/dom';
import { isSpoken } from '@/engine/core/music-model';
import { byId } from '@/engine/data/demo-library';
import { deskCell, homeSlots, tileGlyph } from '@/engine/data/home-widgets';
import { homeApps, itemLabel, launches, widgets } from '@/engine/data/home';
import { icon } from '@/engine/data/icons';
import { options } from '@/engine/data/options';
import { podDisplay4, renderPod4 } from '@/engine/device/pod';
import { endDialSeek4, wheel4 } from '@/engine/device/remote';
import { manualLyric } from '@/engine/screens/lyrics';
import { skipSeconds } from '@/engine/screens/spoken';
import { cfg, current, scene, state, view } from '@/engine/state/store';
import { declare, line4 } from '@/engine/ui/extensions';
import { anim, cover } from '@/engine/ui/kit';
import { remember } from '@/engine/ui/nav';
import { paint } from '@/engine/ui/render';
import { musicClock } from '@/engine/ui/screen-chrome';
import { behind } from '@/engine/data/home-widgets';

// One launcher owns the user's slots. A theme or wheel is just another way of viewing them.

export function wheelSlot4(node){
 const slot=node?.closest('.slot');
 if(!slot)return null;
 const key=homeSlots()[+slot.dataset.slot];
 return key?{key,title:itemLabel(key),widget:!!widgets[key],shortcut:!widgets[key]&&!homeApps[key]}:null
}
export function wheelHomePreview4(node,count){
 const slot=wheelSlot4(node),key=slot?.key,t=current();
 const art=key==='panel'?cover(t):launches[key]?tileGlyph(key):key==='time'||key==='smallClock'?musicClock():key==='later'?cover(byId.get(state.list[state.list.indexOf(t.id)+1]||state.list[0])||t):icon(widgets[key]?.[2]||'grid4',51);
 const title=key==='panel'?t.title:slot?.title||'编辑主屏';
 const note=key==='panel'?t.artist:count>1?'主屏 '+(state.flip+1)+' / '+count:slot?.shortcut?'快捷方式':shortTime();
 return `<button data-pod="select" class="podPreview4">${art}<b class="oneLine">${esc(title)}</b><small class="oneLine">${esc(note)}</small></button>`
}
export function paperMini4(paper,glass){
 const slots=homeSlots(),cells=Array.from({length:6},(_,i)=>deskCell(slots,i)).join('');
 return `<div class="livePaper4" aria-hidden="true" inert><div class="desktop glass${glass}">${behind(paper)}<div class="homePages"><div class="launch">${cells}</div></div></div></div>`
}
export function homeSample4(){
 const choices=options.paper.slice(0,4).map((name,i)=>`<button data-act="paper:${i}" aria-pressed="${cfg.paper===i}"><span>${behind(i)}${cfg.paper===i?'<i>'+icon('tick',16,3)+'</i>':''}</span><b>${name}</b></button>`).join('');
 return `<div class="paperChoice4">${paperMini4(cfg.paper,cfg.glass)}
  <div class="choosePaper">${choices}</div></div>`
}

export const podViews4=['now','lyrics','info'];
export function panelContext4(){return !state.locked&&!state.overlay&&!state.tools&&podViews4.includes(view())&&(view()!=='info'||scene().podDetail5===true)}
export function panelStep4(direction){
 if(!panelContext4())return;
 if(view()==='now'&&isSpoken(current())){if(wheel4.seeking)endDialSeek4(false);return skipSeconds(direction>0?30:-15)}
 const ix=podViews4.indexOf(view()),target=podViews4[(ix+podViews4.length+direction)%podViews4.length];
 if(wheel4.seeking)endDialSeek4(false);
 const source=state.stack.findLastIndex(s=>s.id==='now');
 remember();if(source>=0)state.stack.length=source+1;
 else{state.stack.pop();state.stack.push({id:'now'})}
 if(target!=='now')state.stack.push({id:target,track:state.cur,podDetail5:target==='info'});
 paint(direction<0?'back':'forward',true)
}
export function dotsPanel4(){
 return `<i class="dotsPlay4">${podViews4.map(v=>`<i class="${v===view()?'isHere4':''}"></i>`).join('')}</i>`
}
export function podPager4(title){
 if(!panelContext4()||view()==='now'&&isSpoken(current()))return `<b class="oneLine">${esc(title)}</b>`;
 return `<button data-pod="nextpanel" class="pagerHead4" aria-label="${esc(title)}，切换播放页面"><b>${esc(title)}</b>${dotsPanel4()}</button>`
}
export function podIndex4(){
 if(view()==='lyrics')return constrain(scene().center4??Math.max(0,state.lastLyric||0),0,Math.max((state.lines?.length||1)-1,0));
 if(view()==='info')return scene().line4||0;
 return 0
}
export function podPanels4(){
 const idx=podIndex4(),t=current();
 if(view()==='info'){
  const fields=$$('.page:last-child .pair',pages);
  return `<div class="podDetail4">${fields.slice(idx,idx+5).map(n=>`<div><span>${esc($('span',n).textContent)}</span><b class="oneLine">${esc($('b',n).textContent)}</b></div>`).join('')}</div>`
 }
 if(!state.lines?.length)return `<button data-pod="fold" class="podEmpty4">展开查找歌词</button>`;
 return `<div class="podLines4">${[-1,0,1].map(offset=>{
  const k=idx+offset,l=state.lines[k];
  return `<button class="${offset?'':'on4'}" data-pod="${l&&!l.plain?'line':'resumeLyric'}" data-id="${k}">${esc(l?.text||'')}</button>`
 }).join('')}<button class="podLineTime4" data-pod="resumeLyric"><span data-time></span>${scene().center4==null?esc(t.title):'回到当前'}<span data-time="left"></span></button></div>`
}
export function aimLine4(direction){
 const s=scene(),node=$('.page:last-child .lyricList',pages);
 if(!node||!state.lines.length)return;
 const i=podIndex4(),plain=state.lines[0].plain;
 if(s.center4==null&&!plain&&performance.now()-(s.firstTurn4||-500)>530){
  s.firstTurn4=performance.now();
  const n=wheel4.embedded?$('.podLines4',podDisplay4):node;
  if(n)anim(n,[{transform:'none'},{transform:'translateY('+(-10*direction)+'px)'},{transform:'none'}],309);
  return
 }
 s.center4=constrain(i+direction,0,state.lines.length-1);
 const b=node.children[s.center4];if(!b)return;
 manualLyric();$$('.chosenLine4',node).forEach(n=>n.classList.remove('chosenLine4'));b.classList.add('chosenLine4');
 node.scrollTo({top:b.offsetTop+b.offsetHeight/2-node.clientHeight*.46,behavior:motion.matches||wheel4.embedded?'instant':'smooth'});
 renderPod4()
}

for(const key of ['homeLayout4','menuShortcut4','noStream4','noFolder4','panHome4','shortcutLibrary4','rowPreview4','centered4'])delete cfg[key];
delete cfg.hideRows;
delete cfg.musicExtras4;
declare('info','歌曲信息',['now'],'播放与音效','查看音频格式、标签、码率及文件位置。','info');
on('turn4',dir=>{
 if(!panelContext4())return;
 if(view()==='lyrics'){aimLine4(dir);return true}
 if(view()==='info'&&wheel4.embedded){
  scene().line4=constrain(podIndex4()+dir,0,Math.max(0,$$('.page:last-child .pair',pages).length-5));renderPod4();return true
 }
});
on('action',k=>{if(['line','resync'].includes(k)&&view()==='lyrics'){scene().center4=null;$$('.chosenLine4',pages).forEach(n=>n.classList.remove('chosenLine4'))}});
on('leavingTrack',next=>{if(view()==='lyrics')scene().center4=null;if(scene().podDetail5){scene().track=next;scene().line4=0}});

