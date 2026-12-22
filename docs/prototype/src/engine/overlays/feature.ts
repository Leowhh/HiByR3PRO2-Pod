/**
 * overlays/feature.ts
 * 由 legacy/index.html 拆分：原行 5794-5842
 */
import { showLink, showNow, toLibrary } from '@/engine/core/actions';
import { $$, esc, mmss } from '@/engine/core/dom';
import { successor } from '@/engine/core/media-deck';
import { goSubset, groupKey, groupScore, isHires, isSpoken } from '@/engine/core/music-model';
import { pinAction, pinTray } from '@/engine/core/pins';
import { seek, speedRate, toggle } from '@/engine/core/playback';
import { byId } from '@/engine/data/demo-library';
import { openLayer } from '@/engine/overlays/layer';
import { appOptions } from '@/engine/screens/apps';
import { voiceAction, voiceTray } from '@/engine/screens/spoken';
import { cfg, current, scene, state, view } from '@/engine/state/store';
import { cmd, toast } from '@/engine/ui/kit';
import { navigate } from '@/engine/ui/nav';
import { paint } from '@/engine/ui/render';
import { savePrefs } from '@/engine/core/save';

export function featureLayer(name,data){
 const menu=appOptions(name,data);if(menu)return menu;
 const pin=pinTray(name,data);if(pin)return pin;
 const spokenSheet=voiceTray(name,data);if(spokenSheet)return spokenSheet;
 if(name==='entityRate'){
   const val=groupScore(data);
   return `<div class="veil" data-act="close"></div><div class="tray ratingTray" data-touch="tray"><div class="trayH"><strong class="oneLine">${esc(data.name)}</strong>${cmd('close','关闭','close',19)}</div>
   <div class="rating">${Array.from({length:5},(_,i)=>cmd('assignScore:'+(i+1),i+1+' 星',i<val?'starFill':'star',28,i<val?'hot':'')).join('')}</div><p class="fine">${val?'已评 '+val+' 星，再点相同星数取消。':'只给'+(data.tab==='albums'?'专辑':'歌手')+'评分，歌曲保持不变。'}</p></div>`
 }
 return ''
}
export function featureAction(k,arg,shade){
 if(pinAction(k,arg,shade)||voiceAction(k,arg))return true;
 switch(k){
  case 'tryFade':{
   const n=cfg.gap===2?cfg.fadeSeconds:2;
   if(state.sleepEnd||cfg.loop===2||!successor()){toast('请先关闭单曲循环或选择有下一首的队列');break}
   if(isSpoken(current())){toast('听书不参与交叉淡化');break}
   seek(Math.max(0,current().len-(n+1.5)*speedRate()));if(!state.playing)toggle();if(state.playing)showNow();break}
  case 'allSongs':toLibrary('songs');break;
  case 'albums':toLibrary('albums');break;
  case 'artists':toLibrary('artists');break;
  case 'genres':case 'composers':case 'albumArtists':case 'years':case 'decades':case 'formats':navigate('subLibrary',{by:k});break;
  case 'hires':goSubset('hires','高解析度',isHires);break;
  case 'ranked':navigate('subLibrary',{by:arg,rating:true});break;
  case 'ratedWith':goSubset('ratings',arg+' 星',t=>cfg.ratings[t.id]===+arg);break;
  case 'detailTrack':navigate('info',{track:arg});break;
  case 'daySum':{
   const d=new Date();d.setDate(d.getDate()-6+Number(arg));
   toast((d.getMonth()+1)+' 月 '+d.getDate()+' 日 · '+mmss(cfg.listenDays[d.toDateString()]||0));break}
  case 'peekAlbum':showLink(byId.get(arg),'albums');break;
  case 'groupTools':openLayer('groupMenu',scene().info);break;
  case 'scoreGroup':openLayer('entityRate',shade);break;
  case 'assignScore':{
   const key=groupKey(shade);
   if(cfg.entityRatings[key]===+arg)delete cfg.entityRatings[key];else cfg.entityRatings[key]=+arg;
   savePrefs();paint();toast(cfg.entityRatings[key]?'已评 '+arg+' 星':'已取消评分');break}
  default:return false
 }
 return true
}
export function bindFeature(n){
 if(view()==='home')for(const b of $$('[data-slot] .glTitle strong',n))b.title=b.textContent;
}

