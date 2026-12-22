/**
 * overlays/queue.ts
 * 由 legacy/index.html 拆分：原行 4535-4691
 */
import { modeChange, showNow, tap, toLibrary } from '@/engine/core/actions';
import { heartIcon4 } from '@/engine/core/artwork';
import { player, restartDemo, updateSound } from '@/engine/core/audio-engine';
import { $, constrain, esc, pages } from '@/engine/core/dom';
import { exportPlaylist } from '@/engine/core/files';
import { listIndices4 } from '@/engine/core/library-nav';
import { chooseScope, sortCN } from '@/engine/core/library';
import { cancelBlend } from '@/engine/core/media-deck';
import { groupScore, isSpoken, statsPage, visibleMusic } from '@/engine/core/music-model';
import { namedTypes } from '@/engine/core/pins';
import { elapsed, newQueue, queueTracks, reconnectLocal, setRandom, setTrack, speedRate } from '@/engine/core/playback';
import { accents, layoutNames, loadProfile, makeList, outputName, outputs, snapshots, storeQueue, switchOutput } from '@/engine/core/prefs-model';
import { addedWhen4, listArt4 } from '@/engine/core/scan';
import { byId, library } from '@/engine/data/demo-library';
import { icon } from '@/engine/data/icons';
import { openLayer } from '@/engine/overlays/layer';
import { addToList, dropFromList, listInput, listPicker } from '@/engine/overlays/lists';
import { tray } from '@/engine/overlays/quick';
import { flowIndex, shiftFlow } from '@/engine/screens/flow';
import { empty, row } from '@/engine/screens/library';
import { resyncLyric } from '@/engine/screens/lyrics';
import { toggleCinema } from '@/engine/screens/now';
import { full } from '@/engine/stage/index';
import { cfg, current, isFavorite, lyricNudge, scene, state, view, whenever } from '@/engine/state/store';
import { name4 } from '@/engine/ui/extensions';
import { entries } from '@/engine/ui/guide';
import { cmd, cover, toast } from '@/engine/ui/kit';
import { positionHome } from '@/engine/ui/motion-layout';
import { back, navigate } from '@/engine/ui/nav';
import { albumOrders } from '@/engine/ui/prefs';
import { paint } from '@/engine/ui/render';
import { dbLabel, listAction } from '@/engine/ui/rows';
import { mini, topbar } from '@/engine/ui/screen-chrome';
import { savePoint, savePrefs } from '@/engine/core/save';

export const smartLists={
 recent:['最近播放','recent',()=>visibleMusic().filter(t=>cfg.stats[t.id]).sort((a,b)=>cfg.stats[b.id].at-cfg.stats[a.id].at).map(t=>t.id)],
 frequent:['最常播放','frequent',()=>visibleMusic().filter(t=>cfg.stats[t.id]).sort((a,b)=>cfg.stats[b.id].count-cfg.stats[a.id].count||cfg.stats[b.id].at-cfg.stats[a.id].at).map(t=>t.id)],
 added:['最近添加','plus',()=>visibleMusic().sort((a,b)=>addedWhen4(b)-addedWhen4(a)).map(t=>t.id)],
 rated:['我的评分','star',()=>visibleMusic().filter(t=>cfg.ratings[t.id]).sort((a,b)=>cfg.ratings[b.id]-cfg.ratings[a.id]).map(t=>t.id)]
};
export function playlistList5(){
 const mine=listIndices4().map(([p,k])=>`<div class="plPair4"><button class="listRow" data-act="saved:${k}">
      ${cover(listArt4.has(p.name)?{pic:listArt4.get(p.name)}:byId.get(p.ids.find(id=>byId.has(id)))||{seed:9})}<div class="rowtext"><strong>${esc(p.name)}</strong><small>${p.ids.length} 首</small></div></button>${cmd('plMore4:'+k,'歌单选项','more',20)}</div>`).join('');
 return `<div class="sets lists5">${listAction('makeNamed4','新建歌单','plus','',false)}
    ${mine}
    <h4>自动整理</h4>
    ${Object.entries(smartLists).filter(([key])=>key!=='rated').map(([key,[name,ico,ids]])=>listAction('smart:'+key,name,ico,ids().length+' 首')).join('')}
    ${listAction('ratings','我的评分','star','')+listAction('statsPage','听歌统计','low','')}
    </div>`
}
export function pageShelf(){
  const sc=scene(),savedList=sc.savedList;
  const orig=savedList?savedList.ids:smartLists[sc.smart][2]();
  const ids=chooseScope(orig.filter(id=>byId.has(id)));if(savedList?.byTitle4)ids.sort((a,b)=>sortCN.compare(name4(byId.get(a)),name4(byId.get(b))));state.filtered=ids.slice();
  const missing=orig.length-ids.length;
  return `${topbar(sc.label,savedList?cmd('listMenu','歌单选项','more',22):'')}
  ${orig.length?`<div class="scroll detailList" data-touch="scroll">
  ${missing?listAction('import',missing+' 首待重新导入','import'):''}
  ${ids.length?`<div class="duo inShelf"><button data-act="all">${icon('play',15)}播放全部</button><button data-act="mixall">${icon('shuffle',17)}随机播放</button></div>`:''}
  ${ids.map(id=>row(byId.get(id),{stat:sc.smart})).join('')}</div>`:savedList?empty('queue','歌单是空的','长按歌曲或专辑，选择「加入歌单」。','library','去音乐库'):empty(sc.smart==='rated'?'star':'clock',sc.smart==='rated'?'还没有评分':'还没有播放记录',sc.smart==='rated'?'在播放页长按爱心，给歌曲评 1 到 5 星。':'达到收听门槛后会出现在这里。','now','去播放页')}${mini()}`
}
export function heartButton(){
  const full=isFavorite();
  return `<button data-act="favorite" aria-pressed="${full}" aria-label="${full?'取消喜欢':'喜欢'}，长按评分" class="fave ${full?'hot':''}">${heartIcon4(state.cur)}</button>`
}
export function ratingOverlay(id){
  const t=byId.get(id),val=cfg.ratings[id]||0;
  return `<div class="veil" data-act="close"></div><div class="tray ratingTray" data-touch="tray">
    <div class="trayH"><strong class="oneLine">${esc(t.title)}</strong>${cmd('close','关闭','close',19)}</div>
    <div class="rating">${Array.from({length:5},(_,i)=>cmd('score:'+(i+1),i+1+' 星',i<val?'starFill':'star',28,i<val?'hot':'')).join('')}</div>
    <p class="fine">${val?'已评 '+val+' 星，再点相同分值可取消。':'点星星评分，点同一颗星取消。'}</p></div>`
}
export function extraOverlay(name,data){
  switch(name){
    case 'rate':return ratingOverlay(data);
    case 'listPicker':return listPicker(data);
    case 'nameList':return listInput(data);
    case 'queueTools':return tray('播放队列',[
      ['reorder','调整队列顺序','handle'],['saveQueue','存为歌单','save'],['collections','查看歌单','queue'],['here','定位当前曲目','eq']]);
    case 'groupMenu':return tray(data.name,[['groupNext','下一首播放','addnext'],['groupLast','移至队尾','queue'],['groupAdd','加入歌单','plus'],...(namedTypes.includes(data.tab)?[['pinGroup','添加到主屏幕','home']]:[]),['groupSave','存为新歌单','save'],...(['albums','artists','albumArtists'].includes(data.tab)?[['scoreGroup',groupScore(data)?'评分 · '+groupScore(data)+' 星':'评分','star']]:[]),...(view()==='flow'||data.tab==='albums'?[['flowSort','专辑排序','sort']]:[])]);
    case 'flowSort':return tray('专辑排序',albumOrders.map((s,i)=>['flowOrder:'+i,s,'',cfg.albumSort===i]));
    case 'lyricopts':
      if(state.lines?.[0]?.plain)return tray('纯文本歌词',[['biglyrics','大字全屏','expand',cfg.fullLyrics],['media5:'+state.cur,'封面与歌词','lyrics'],['info','歌曲信息','info']]);
      if(!state.lines?.length)return tray('歌词',[['media5:'+state.cur,'封面与歌词','lyrics'],['info','歌曲信息','info']]);
      return tray('歌词'+(lyricNudge()?' · '+dbLabel(lyricNudge())+' 秒':''),[
      ['biglyrics','大字全屏','expand',cfg.fullLyrics],['media5:'+state.cur,'封面与歌词','lyrics'],['offset:-0.5','延后 0.5 秒','minus'],['offset:0.5','提前 0.5 秒','plus'],['offset:0','还原时间偏移','rewind'],['info','歌曲信息','info']]);
    case 'presetMenu':return tray(cfg.ownPresets[data].title,[['usePreset:'+data,'应用预设','tick'],['deletePreset:'+data,'删除此预设','minusCircle']]);
    case 'repairMissing':return tray('还有 '+data+' 首待匹配',[['import','重新选择音频文件','import'],['folderImport','选择原文件夹','folder'],['close','稍后再试','close']]);
    case 'listMenu':return tray(scene().label,[['editThis4','编辑歌单','handle'],['rename','重命名','keyboard'],['listSort4','歌曲排序','sort'],['mixall','随机播放','shuffle'],['repairPlaylist','修复歌单','rotate'],['saveM3u','导出 M3U8','save'],['listNext','下一首播放','addnext'],['listLast','移至队尾','queue'],['pinList','添加到主屏幕','home'],['listDelete','删除歌单','minusCircle']]);
    case 'layout':return tray('播放页布局',layoutNames.map((s,i)=>['setLayout:'+i,s,['queue','disc'][i],cfg.layout===i]));
    case 'accent':return tray('强调色',accents.map(([name],i)=>['setAccent:'+i,name,'',cfg.accent===i]));
    case 'speed':return tray('播放速度',[.75,1,1.25,1.5,1.75,2].map(n=>['setSpeed:'+n,n+'×','',speedRate()===n]));
    case 'output':return tray('输出配置 · 模拟',outputs.map((o,i)=>['switchOut:'+i,o,'phones',cfg.output===o]));
    case 'eqOptions':return tray('音效选项',[
      ['pin:eq','添加到主屏幕','home'],['saveEq','保存当前音效','save'],['myEQ','我的预设','queue'],['eqReset','恢复平直','rewind'],['playPrefs','播放设置','playTune']]);
  }
  return ''
}
export function extraAction(k,arg,shade){
  switch(k){
    case 'collections':toLibrary('collections');break;
    case 'myEQ':case 'sound':case 'flow':
      navigate(k);break;
    case 'rate':openLayer('rate',arg||state.cur);break;
    case 'score':
      if(cfg.ratings[shade]===+arg)delete cfg.ratings[shade];else cfg.ratings[shade]=+arg;
      savePrefs();paint();toast(cfg.ratings[shade]?'已评 '+arg+' 星':'已取消评分');break;
    case 'smart':navigate('shelf',{label:smartLists[arg][0],smart:arg});break;
    case 'saved':navigate('shelf',{label:cfg.lists[+arg].name,savedList:cfg.lists[+arg]});break;
    case 'playOptions':tap(isSpoken(current())?'chapterMenu':'trackmenu');break;
    case 'groupAdd':if(shade.tracks.length>500){toast('最多一次加入 500 首');break}openLayer('listPicker',{label:shade.name,ids:shade.tracks});break;
    case 'addSong':openLayer('listPicker',{ids:[arg]});break;
    case 'nameList':openLayer('nameList',shade);break;
    case 'rename':openLayer('nameList',{edit:scene().savedList});break;
    case 'toList':addToList(shade.ids,cfg.lists[+arg]);break;
    case 'dropSong':dropFromList(arg);break;
    case 'presetMenu':openLayer('presetMenu',+arg);break;
    case 'append':queueTracks([arg],false);break;
    case 'rnd':cfg.loop=0;setRandom(arg!=='off','song');modeChange(arg==='off'?'顺序播放':'随机播放');break;
    case 'groupmenu':openLayer('groupMenu',state.groupItems[+arg]);break;
    case 'groupNext':case 'groupLast':queueTracks(shade.tracks,k==='groupNext');break;
    case 'groupSave':toast('已保存「'+makeList(shade.name,shade.tracks)+'」');break;
    case 'listNext':case 'listLast':queueTracks(state.filtered,k==='listNext');break;
    case 'flowOrder':{
      const prev=view()==='flow'?state.groupItems[flowIndex(scene().idx)]?.name:null;
      cfg.albumSort=+arg;savePrefs();if(prev)scene().focus=prev;paint('fade');break}
    case 'flowprev':case 'flownext':shiftFlow(k==='flowprev'?-1:1);break;
    case 'flowopen':case 'flowOpts':{
      const g=state.groupItems[flowIndex(scene().idx)];
      if(g.act){tap(g.act);if(k==='flowOpts'&&g.act.startsWith('saved:'))openLayer('listMenu')}
      else if(k==='flowopen')navigate('group',{info:g},'forward');else openLayer('groupMenu',g);break}
    case 'flowPlay':{
      const g=state.groupItems[flowIndex(scene().idx)];if(!g.tracks.length){if(g.act)tap(g.act);else toast('没有可播放的内容');break}cfg.random=false;savePrefs();
      newQueue(g.tracks,g.name);setTrack(g.tracks[0],true);showNow();break}
    case 'saveQueue':{
      if(view()==='library'&&scene().tab==='collections'){const label=makeList('',state.list);paint();toast('已保存「'+label+'」')}
      else storeQueue();break
    }
    case 'repairPlaylist':{
      const playlist=scene().savedList;reconnectLocal();const n=playlist.ids.filter(id=>!byId.has(id)).length;paint();
      if(n)openLayer('repairMissing',n);else toast('歌单中的曲目均已匹配');break}
    case 'listDeleteOk4':{
      const at=cfg.lists.indexOf(scene().savedList);if(at<0)break;const [old]=cfg.lists.splice(at,1);if(!savePrefs()){cfg.lists.splice(at,0,old);toast('存储空间不足，删除已撤回');break}back();
      toast('已移除歌单',()=>{cfg.lists.splice(at,0,old);paint();savePrefs()});break}
    case 'saveM3u':exportPlaylist(scene().savedList);break;
    case 'biglyrics':cfg.fullLyrics=!cfg.fullLyrics;savePrefs();paint('fade');break;
    case 'offset':
      if(+arg)cfg.lineOffsets[state.cur]=constrain(lyricNudge()+Number(arg),-15,15);
      else delete cfg.lineOffsets[state.cur];
      savePrefs();resyncLyric();toast('本曲歌词偏移 '+dbLabel(lyricNudge())+' 秒');break;
    case 'reorder':case 'orderDone':state.orderEdit=k==='reorder';paint();break;
    case 'bump':{const from=state.list.indexOf(arg);moveQueueItem(from,from===0?1:from-1);break}
    case 'here':scene().y=undefined;paint('',true);break;
    case 'eqOptions':case 'listMenu':case 'speed':case 'layout':case 'output':case 'accent':case 'flowSort':case 'lyricopts':openLayer(k);break;
    case 'setLayout':cfg.layout=+arg;savePrefs();paint('fade');break;
    case 'setAccent':cfg.accent=+arg;savePrefs();paint();break;
    case 'setSpeed':{
      cancelBlend();state.pos=elapsed();state.clock=whenever();if(isSpoken(current()))cfg.spokenSpeed=+arg;else cfg.speed=+arg;savePrefs();
      if(state.playing){if(current().demo)restartDemo();else player.playbackRate=speedRate()}
      paint();break
    }
    case 'saveEq':{
      const title='预设 '+(cfg.eqNumber=(cfg.eqNumber||0)+1);
      cfg.ownPresets.unshift({...snapshots(),title});savePrefs();paint();toast('已保存「'+title+'」');break}
    case 'usePreset':{
      const p=cfg.ownPresets[+arg];cfg.peqOn=false;cfg.gains=p.gains.slice();cfg.preamp=p.preamp;cfg.eqOn=true;
      savePrefs();updateSound();back();toast('已应用「'+p.title+'」');break}
    case 'deletePreset':{
      const [p]=cfg.ownPresets.splice(+arg,1);savePrefs();paint();
      toast('已删除预设',()=>{cfg.ownPresets.splice(+arg,0,p);savePrefs();paint()});break}
    case 'switchOut':switchOutput(outputs[+arg],cfg.linked);paint();toast(outputName()+' · 音量 '+cfg.vol+' · 模拟');break;
    case 'peroutput':
      if(cfg.perOutput)cfg.outputEq[outputName()]=snapshots();
      cfg.perOutput=!cfg.perOutput;if(cfg.perOutput){loadProfile();updateSound()}savePrefs();paint();break;
    case 'guard':case 'mono':cfg[k]=!cfg[k];updateSound();savePrefs();paint();break;
    case 'homePage':state.flip=+arg;positionHome(pages.lastElementChild,true);break;
    case 'focus':toggleCinema();break;
    default:return false;
  }
  return true
}
export function moveQueueItem(from,to){
  state.continuation=null;cancelBlend();
  to=constrain(to,0,state.list.length-1);
  if(from<0||from===to)return;
  state.prevRound4=state.forwardRound4=null;const arr=state.list.slice();state.list=arr;arr.splice(to,0,...arr.splice(from,1));state.base=arr.slice();state.extra=[];savePoint();paint();
  toast('已移到第 '+(to+1)+' 首',()=>{
    arr.splice(from,0,...arr.splice(to,1));state.base=arr.slice();savePoint();paint()
  })
}

