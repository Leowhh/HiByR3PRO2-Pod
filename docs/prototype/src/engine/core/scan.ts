/**
 * core/scan.ts
 * 由 legacy/index.html 拆分：原行 7769-7937
 */
import { tap, toLibrary } from '@/engine/core/actions';
import { $, el, esc, fire, on, pages } from '@/engine/core/dom';
import { audioFile, filePath, importFiles, importing, nameKey } from '@/engine/core/files';
import { canPlay4 } from '@/engine/core/library-nav';
import { chooseScope, sortCN } from '@/engine/core/library';
import { isSpoken, visibleMusic } from '@/engine/core/music-model';
import { newQueue, queueTracks, reconnectLocal, setTrack } from '@/engine/core/playback';
import { validMediaPath4 } from '@/engine/core/queue-model';
import { omitTrack4 } from '@/engine/core/remove-track';
import { usbStorage } from '@/engine/core/usb';
import { byId, library } from '@/engine/data/demo-library';
import { icon, paths } from '@/engine/data/icons';
import { boardNote, diskPartitions, tfBlock, tfHere, tfReason, tfTitle } from '@/engine/device/board';
import { openLayer } from '@/engine/overlays/layer';
import { afterLibraryPick } from '@/engine/overlays/quick-actions';
import { playBar5, row } from '@/engine/screens/library';
import { keys, root } from '@/engine/stage/index';
import { cfg, scene, state, view } from '@/engine/state/store';
import { addActions, ask4, bottom4, button4, chip4, choice4, declare, drawOn4, featurePage, fileInput4, hero4, hint4, line4, popup4, register, resetTop, section4 } from '@/engine/ui/extensions';
import { cmd, toast } from '@/engine/ui/kit';
import { back, navigate } from '@/engine/ui/nav';
import { paint, routes } from '@/engine/ui/render';
import { meter4 } from '@/engine/ui/extensions';
import { savePrefs } from '@/engine/core/save';

// The browser has read-only access to explicitly selected files, scoped to this page.
export const scan4={sources:new Map(),seen:new Map(),rules:new Map(),omit:new Set(),areas:new Set(),last:null,job:null,version:0},listArt4=new Map();
export const parentPath4=path=>String(path||'').split('/').slice(0,-1).join('/'),sideKey4=f=>parentPath4(filePath(f))+'/'+nameKey(f.name);
export const stamp4=f=>[f.size,f.lastModified].join('/'),addedWhen4=t=>t.created4||t.ordinal||0;
export const within4=(path,root)=>!root||path===root||path.startsWith(root+'/');
export const isMarker4=name=>/^\.?database\.(?:un)?ignore$/i.test(name);
export function excluded4(t){
 if(!t)return true;
 const path=t.path||'';if(omitTrack4(t))return true;
 let dir=parentPath4(path);
 for(;;){
  if(scan4.rules.has(dir))return scan4.rules.get(dir);
  if(!dir)break;dir=parentPath4(dir)
 }
 return false
}
export function inLibrary4(t){return (cfg.showDemo||!t.demo)&&!isSpoken(t)&&!excluded4(t)}
export function invalidateLibrary4(){
 scan4.version++;state.groupItems=[];state.cachedLib4=null;
 for(const s of state.stack){delete s.results4;delete s.cache4}
}
export function prepareScan4(files){
 const arr=[];
 for(const f of files){
  const path=filePath(f);
  if(!validMediaPath4(path)||path.split('/').slice(0,-1).some(s=>s.startsWith('.')))continue;
  if(isMarker4(f.name)){scan4.rules.set(parentPath4(path),!/unignore$/i.test(f.name));continue}
  if(f.name.startsWith('.'))continue;
  arr.push(f)
 }
 return arr
}
export function showScanning4(){
 const j=scan4.job;if(!j||view()!=='scan4'||state.off)return;
 const text=el('scanDone4'),bar=el('scanBar4');
 if(text)text.textContent=j.done+' / '+j.count;if(bar)bar.firstChild.style.width=j.done/Math.max(1,j.count)*100+'%'
}
export async function updateLibrary4(all=false,limited=false){
 if(usbStorage()||!tfHere()&&!diskPartitions().length)return toast(tfBlock());
 if(importing||scan4.job){toast('扫描正在进行');return}
 const picks=Array.from(scan4.areas),src=Array.from(scan4.sources.values()).filter(f=>!limited||picks.some(path=>within4(filePath(f),path))||isMarker4(f.name));
 const touched=new Set(src.filter(f=>!audioFile(f)&&!isMarker4(f.name)&&stamp4(f)!==scan4.seen.get(filePath(f))).map(f=>parentPath4(filePath(f))));
 const filtered=prepareScan4(src).filter(f=>all||!audioFile(f)||scan4.seen.get(filePath(f))!==stamp4(f)||touched.has(parentPath4(filePath(f))));
 const count=filtered.filter(audioFile).length;
 const demo=!src.length,job=scan4.job={done:0,count:demo?library.length:count,cancelled:false};
 if(view()==='scanTree4')back();paint();
 try{
  let res={unreadable:0,restoredRefs:0};
  if(demo){
   for(let i=0;i<library.length&&!job.cancelled;i+=6){
    job.done=Math.min(i+6,library.length);showScanning4();
    await new Promise(done=>setTimeout(done,85))
   }
   res.restoredRefs=reconnectLocal()
  }else if(filtered.length){
   res=await importFiles(filtered,'',job)||res;
   if(!job.cancelled)for(const f of filtered)if(!audioFile(f))scan4.seen.set(filePath(f),stamp4(f))
  }
  if(all)scan4.omit.clear();
  scan4.last={title:job.cancelled?'扫描已停止':demo?'曲库索引已刷新':'扫描完成',body:(demo?'当前曲库 '+library.length+' 首':'读取 '+job.done+' 个音频 · 沿用 '+Math.max(0,src.filter(audioFile).length-count)+' 个')+'，重新匹配 '+res.restoredRefs+' 首'+(res.unreadable?'，跳过 '+res.unreadable+' 项':'')};
  invalidateLibrary4()
 }catch{scan4.last={title:'扫描未完成',body:'已有的收藏和播放记录均已保留。请重新选择目录。'}}
 finally{scan4.job=null;drawOn4('scan4','music','library')}
}
export function readScan4(files){
 if(!tfHere())return toast(tfBlock());
 if(scan4.job)return;
 const roots=new Set(files.map(f=>filePath(f).split('/')[0]));
 for(const p of scan4.sources.keys())if(roots.has(p.split('/')[0]))scan4.sources.delete(p);
 for(const p of scan4.rules.keys())if(roots.has(p.split('/')[0]))scan4.rules.delete(p);
 for(const f of files)scan4.sources.set(filePath(f),f);
 fire('fileSelection',files);
 scan4.last=null;scan4.areas.clear();paint();if(cfg.scanMode===1)return updateLibrary4()
}

export function treeChildren4(paths,root){
 const parts=new Set();
 for(const p of paths){
  if(!within4(p,root))continue;
  const tail=p.slice(root?root.length+1:0);
  if(tail.includes('/'))parts.add((root?root+'/':'')+tail.split('/')[0])
 }
 return [...parts].sort(sortCN.compare)
}

export function pickFolder4(path){
 const picks=scan4.areas,par=[...picks].find(a=>within4(path,a));
 if(par)picks.delete(par);
 else{for(const p of picks)if(within4(p,path))picks.delete(p);picks.add(path)}
 paint()
}

export function folderList5(){
 const s=scene(),rows=visibleMusic();
 if(s.dir4==null){
  const roots=treeChildren4(rows.map(t=>t.path),'');
  s.dir4=roots.length===1&&rows.every(t=>within4(t.path,roots[0]))?roots[0]:'';
  s.entryDir5=s.dir4
 }
 if(s.dir4&&!rows.some(t=>within4(t.path,s.dir4)))s.dir4='';
 const root=s.dir4||'';
 const keys=treeChildren4(rows.map(t=>t.path),root);
 const sorted=rows.filter(t=>parentPath4(t.path)===root).sort((a,b)=>sortCN.compare(a.path,b.path));
 const files=chooseScope(sorted.map(t=>t.id));
 s.folderData4=keys.map(path=>({tab:'folders',key:'f|'+path,name:path.split('/').pop(),path,tracks:rows.filter(t=>within4(t.path,path)).sort((a,b)=>sortCN.compare(a.path,b.path)).map(t=>t.id)}));
 const pathBar=root?`<button data-act="upDir5" class="dir5">${icon('back',18)}<b class="oneLine" dir="auto">${esc(root.split('/').pop())}</b><small>上一级</small></button>`:'';
 return `<div class="folderList5">${pathBar}${s.folderData4.map(({name,tracks},i)=>line4('walk4:'+i,name,tracks.length+' 首',icon('folder',25))).join('')}
 ${files.length?playBar5(files.length)+sorted.map(t=>row(t)).join(''):keys.length?'':hint4('这里还没有音乐。')+button4('folderImport','导入文件夹','import')}</div>`
}
export function scopeFolder4(i){
 const g=scene().folderData4[i];state.heldFolder4=g;
 popup4(g.name,[['dirPlay4','播放全部','play'],['dirShuffle4','随机播放','shuffle'],['dirNext4','下一首播放','addnext'],['dirTail4','移至队尾','queue'],['dirSave4','加入歌单','plus'],['dirHide4','移出本次曲库','minusCircle']])
}
export function setFolderQueue4(g,shuffle){
 if(!canPlay4())return;
 cfg.random=shuffle;cfg.randomMode='song';if(shuffle)cfg.loop=0;savePrefs();
 const first=shuffle?g.tracks[Math.floor(Math.random()*g.tracks.length)]:g.tracks[0];
 newQueue(g.tracks,g.name,first);state.continuation={tab:'folders',key:g.path,tree:true};setTrack(first,true);afterLibraryPick()
}

export function ascend5(){
 const s=scene(),from=s.back4?.pop();
 if(!from&&!s.dir4)return false;
 s.dir4=from?from.dir:parentPath4(s.dir4);s.y=from?.y||0;paint('back',true);return true
}

fileInput4('findRoot4','',true,readScan4).webkitdirectory=true;
declare('scan4','更新音乐库',['music'],'音乐与歌单','增量扫描、全量重读、选择多个目录。','rotate',()=>{
 if(usbStorage()||!tfHere()&&!diskPartitions().length)return featurePage('更新音乐库',boardNote(tfTitle(),tfReason(),'storage')+button4(usbStorage()?'usb':'storageInfo','查看存储状态','storage'));
 const job=scan4.job,sources=[...scan4.sources.values()],size=sources.filter(audioFile).length;
 let hero=job?`<section class="element4 scanHero4"><strong>正在扫描</strong><p id="scanDone4">${job.done} / ${job.count}</p>${meter4(100*job.done/Math.max(1,job.count),'scanBar4')}</section>`:
 scan4.last?hero4(scan4.last.title,scan4.last.body):hero4('曲库中有 '+visibleMusic().length+' 首',size?'目录内有 '+size+' 个待检查的音频文件。':'选择本机文件夹，或先刷新现有曲库。');
 return featurePage('更新音乐库',hero+(job?button4('cancelScan4','停止扫描'):section4(
 choice4('scanMode','扫描音乐模式')+
 line4('findRoot4','选择文件夹',size?[...new Set(sources.map(f=>filePath(f).split('/')[0]))].join('、'):'授权在本页有效',chip4('folder',3))+
 line4('incremental4','立即扫描','仅读取新增或有变化的文件',chip4('rotate',5))+
 line4('scanTree4','扫描指定目录',scan4.areas.size?'已选 '+scan4.areas.size+' 项':'可跨目录多选',chip4('tick',0))+
 line4('scanEvery4','完整扫描','重新读取标签，找回移出的歌曲',chip4('library',7)))+hint4('r140 扫描 FLAC、WAV、MP3、APE，支持 CUE 分轨。网页试听能力以浏览器为准。')))
});
routes.scanTree4=()=>{
 const s=scene(),root=s.dir4||'',all=[...scan4.sources.keys()].filter(p=>!p.split('/').some(part=>part.startsWith('.')));
 const rows=s.branches4=treeChildren4(all,root);
 const content=rows.map((path,i)=>{
  const count=all.filter(p=>within4(p,path)&&audioFile({name:p})).length,check=[...scan4.areas].some(r=>within4(path,r));
  return `<div class="branch4">${line4('childScan4:'+i,path.split('/').pop(),count+' 个音频',icon('folder',21),treeChildren4(all,path).length?icon('right',14):'<i></i>')}${cmd('checkScan4:'+i,check?'取消选择':'选择',check?'tick':'plus',20,check?'hot':'')}</div>`
 }).join('');
 return featurePage(root.split('/').pop()||'选择目录',(!root?'':button4('upScan4','上一级','back'))+(content?section4(content):hero4('尚未选择目录','先从本机选取一个音乐文件夹。',button4('findRoot4','选择文件夹','folder'))),cmd('clearScan4','取消全部','close',21),'',bottom4('startSome4','扫描已选目录 · '+scan4.areas.size,'rotate'))
};
addActions({
 incremental4:()=>updateLibrary4(),scanEvery4:()=>updateLibrary4(true),
 cancelScan4:()=>{if(scan4.job)scan4.job.cancelled=true},
 clearScan4:()=>{scan4.areas.clear();back()},
 childScan4:i=>{const path=scene().branches4[i];if(treeChildren4(scan4.sources.keys(),path).length){scene().dir4=path;resetTop()}else pickFolder4(path)},
 upScan4:()=>{scene().dir4=parentPath4(scene().dir4);resetTop()},
 checkScan4:i=>pickFolder4(scene().branches4[i]),
 startSome4:()=>scan4.areas.size?updateLibrary4(false,true):toast('先选择要扫描的目录')
});
on('back',k=>{if(k==='scanTree4'&&scene().dir4){tap('upScan4');return true}});
register('folders',()=>toLibrary('folders'));
on('hold',b=>{if(b?.dataset.act?.startsWith('walk4:')){scopeFolder4(+b.dataset.act.slice(6));return true}});
addActions({
 upDir5:()=>ascend5(),
 walk4:i=>{const s=scene(),g=s.folderData4[i];(s.back4||=[]).push({dir:s.dir4||'',y:$('.page:last-child .scroll',pages).scrollTop});s.dir4=g.path;resetTop()},
 findFolder4:id=>{const t=byId.get(id);if(t)navigate('library',{tab:'folders',dir4:parentPath4(t.path)})},
 dirPlay4:()=>setFolderQueue4(state.heldFolder4,false),dirShuffle4:()=>setFolderQueue4(state.heldFolder4,true),
 dirNext4:()=>queueTracks(state.heldFolder4.tracks,true),dirTail4:()=>queueTracks(state.heldFolder4.tracks,false),
 dirSave4:()=>{const g=state.heldFolder4;if(g.tracks.length>500)return toast('最多一次加入 500 首');openLayer('listPicker',{ids:g.tracks,label:g.name})},
 dirHide4:()=>{const g=state.heldFolder4;ask4('移出本次曲库？','仅移除「'+g.name+'」下的曲目，原文件保留。','移出',()=>{
  g.tracks.forEach(id=>scan4.omit.add(id));invalidateLibrary4();paint();toast('已移出 '+g.tracks.length+' 首',()=>{g.tracks.forEach(id=>scan4.omit.delete(id));invalidateLibrary4();paint()})
 })},
});
on('back',k=>k==='library'&&scene().tab==='folders'&&scene().back4?.length&&ascend5());

