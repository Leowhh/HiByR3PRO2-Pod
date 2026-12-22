/**
 * core/list-edit.ts
 * 由 legacy/index.html 拆分：原行 7683-7768
 */
import { tap } from '@/engine/core/actions';
import { $, el, on, pad } from '@/engine/core/dom';
import { filePath, fileStem, matchPlaylist, playlistText4, readTextFile } from '@/engine/core/files';
import { sortCN } from '@/engine/core/library';
import { localZip4 } from '@/engine/core/local-tags';
import { makeList } from '@/engine/core/prefs-model';
import { listChange4, shiftEntry4, validMediaPath4 } from '@/engine/core/queue-model';
import { makeZip4 } from '@/engine/core/tone-banks';
import { saveBlob } from '@/engine/core/tone';
import { byId, library } from '@/engine/data/demo-library';
import { icon } from '@/engine/data/icons';
import { openLayer } from '@/engine/overlays/layer';
import { keys } from '@/engine/stage/index';
import { cfg, scene, state, view } from '@/engine/state/store';
import { addActions, ask4, button4, featurePage, fileInput4, footer4, hint4, input4, line4, name4, norm4, panel4, panels4, persist4, popup4, resetTop, section4, select4, slug4, text4, toggle4 } from '@/engine/ui/extensions';
import { cmd, cover, toast } from '@/engine/ui/kit';
import { navigate } from '@/engine/ui/nav';
import { category } from '@/engine/ui/prefs';
import { paint, routes } from '@/engine/ui/render';
import { savePrefs } from '@/engine/core/save';

export function addResults4(s){
 if(!s.cache4||s.cache4.length!==library.length)s.cache4=library.slice().sort((a,b)=>sortCN.compare(name4(a),name4(b)));
 const q=norm4(s.search4),match=q?s.cache4.filter(t=>[t.title,t.artist,t.album,t.py,t.tp].some(x=>norm4(x).includes(q))):s.cache4;
 const start=s.start4||0,end=start+500,rows=match.slice(start,end);
 s.visible4=rows.map(t=>t.id);const set=new Set(s.savedList.ids),enabled=rows.filter(t=>!set.has(t.id)).length;
 return category('结果 · '+match.length,rows.length?
  line4('addVisible4','加入本页新曲',enabled+' 首',icon('plus',20))+
  rows.map((t,i)=>line4('addEntry4:'+i,name4(t),t.artist,cover(t),icon(set.has(t.id)?'tick':'plus',18),set.has(t.id)?'already4':'')).join('')+(end<match.length?line4('plNext4:1','后 500 首'):'')+(start?line4('plNext4:-1','前 500 首'):''):hint4('没有匹配的歌曲。'))
}

export function addEntries4(ids){
 const s=scene(),list=s.savedList,currentSet=new Set(list.ids);
 const fresh=ids.filter(id=>!currentSet.has(id));
 if(!fresh.length)return toast('已加入歌单');
 if(!listChange4(list,list.ids.concat(fresh)))return;
 paint();toast('已加入 '+fresh.length+' 首')
}

export function batchLists4(drop){
 const s=scene(),lists=cfg.lists.filter(l=>s.picked4.has(l));
 if(!lists.length)return toast('请选择歌单');
 if(!drop){
  const files=lists.map((l,i)=>['Playlists/'+pad(i+1)+' '+slug4(l.name)+'.m3u8',playlistText4(l)]).filter(pair=>pair[1]);
  if(!files.length)return toast('请先匹配歌单内的音频');
  saveBlob('R3-Playlists.zip',makeZip4(files),'application/zip');toast('已导出 '+files.length+' 张歌单');return
 }
 ask4('删除 '+lists.length+' 张歌单？','只删除歌单，保留全部音频文件。','删除',()=>{
  const before=cfg.lists;cfg.lists=before.filter(l=>!lists.includes(l));
  if(!savePrefs()){cfg.lists=before;toast('删除失败，歌单已保留');return}
  s.picked4.clear();paint();toast('已删除歌单',()=>{cfg.lists=before;savePrefs();paint()})
 })
}

routes.addPicker4=()=>{
 const s=scene();
 return featurePage('添加歌曲',`<div class="searchInList4">${text4('plQuery4','歌名、歌手或专辑',s.search4||'').replace('<input','<input data-enter="plFind4"')}${cmd('plFind4','搜索','search',21)}</div><div id="plResults4">${addResults4(s)}</div>`,cmd('back','完成','tick',23))
};
routes.listBatch4=()=>{
 const s=scene(),set=s.picked4||=new Set();
 return featurePage('选择歌单',section4(toggle4('plAll4','全选',set.size===cfg.lists.length&&set.size>0))+category('已选 '+set.size+' 张',cfg.lists.map((list,i)=>line4('plToggle4:'+i,list.name,list.ids.length+' 首',icon('queue',18),icon(set.has(list)?'tick':'plus',20),set.has(list)?'already4':'')).join('')||hint4('暂无可选歌单。')),cmd('readLists4','导入歌单','import',21),'',footer4(`<div class="twin4">${button4('multiDrop4','删除','minusCircle')}${button4('multiExport4','导出','save','solid')}</div>`))
};
fileInput4('readLists4','.m3u,.m3u8,.zip',true,async files=>{
 let count=0,skipped=0;
 const accept=(path,text)=>{
  const name=fileStem(path.split('/').pop());
  if(!validMediaPath4(path)||!name||!matchPlaylist(text,name))skipped++;else count++
 };
 for(const f of files){
  try{
   if(/\.zip$/i.test(f.name)){
    const read=await localZip4(f);
    for(const path of read.keys)if(/\.m3u8?$/i.test(path)&&!path.split('/').pop().startsWith('.'))accept(path,await read(path,2*1024*1024))
   }else if(!f.name.startsWith('.'))accept(filePath(f),await readTextFile(f))
  }catch{skipped++}
 }
 paint();toast('已导入 '+count+' 张'+(skipped?' · 未匹配 '+skipped+' 张':''))
});
panels4.set('confirmList4',d=>panel4('confirmList4','删除歌单？',hint4('「'+d.name+'」将从歌单中删除，音频文件保留。')+`<div class="twin4">${button4('listMenu','取消')}${button4('listDeleteOk4','删除歌单','minusCircle')}</div>`));
addActions({
 listDelete:()=>openLayer('confirmList4',scene().savedList),
 plMore4:i=>{tap('saved:'+i);openLayer('listMenu')},
 listSort4:()=>select4('setListSort4',['加入顺序','歌名'],+!!scene().savedList.byTitle4,'歌单歌曲排序'),
 setListSort4:i=>{scene().savedList.byTitle4=!!+i;persist4()},
 editThis4:()=>navigate('listEdit4',{savedList:scene().savedList}),
 makeNamed4:()=>input4('新建歌单','输入歌单名','',name=>{
  if(!name||cfg.lists.some(l=>norm4(name)===norm4(l.name)))return toast(name?'已有同名歌单':'名称不能为空');
  makeList(name,[]);const savedList=cfg.lists[0];if(view()==='listEdit4'){scene().savedList=savedList;resetTop()}else navigate('listEdit4',{savedList})
 },36),
 seedList4:()=>{makeList('',state.list);scene().savedList=cfg.lists[0];resetTop()},
 plSelect4:i=>{scene().editRow4=+i;paint()},moveItem4:d=>shiftEntry4(+d),
 deleteEntry4:()=>{
  const s=scene(),l=s.savedList,i=s.editRow4,id=l.ids[i];if(!id)return toast('请先添加歌曲');
  ask4('从歌单移除？',byId.has(id)?name4(byId.get(id)):'待匹配的曲目','移除',()=>{if(listChange4(l,l.ids.filter((_,j)=>j!==i)))paint()})
 },
 addPicker4:()=>navigate('addPicker4',{savedList:scene().savedList,cache4:scene().cache4||=library.slice().sort((a,b)=>sortCN.compare(name4(a),name4(b)))}),
 plFind4:()=>{scene().search4=el('plQuery4').value.trim();scene().start4=0;resetTop()},
 plNext4:d=>{scene().start4+=+d*500;resetTop()},
 addEntry4:i=>addEntries4([scene().visible4[i]]),addVisible4:()=>addEntries4(scene().visible4),
 plToggle4:i=>{const a=cfg.lists[i],set=scene().picked4;if(set.has(a))set.delete(a);else set.add(a);paint()},
 plAll4:()=>{const s=scene();s.picked4=s.picked4.size===cfg.lists.length?new Set():new Set(cfg.lists);paint()},
 multiExport4:()=>batchLists4(false),multiDrop4:()=>batchLists4(true)
});
on('hold',b=>{const a=b?.dataset.act;
 if(a?.startsWith('saved:')){tap('plMore4:'+a.slice(6));return true}
 if(view()==='listEdit4'&&a?.startsWith('plSelect4:')){scene().editRow4=+a.split(':')[1];paint();popup4('调整歌曲',[['moveItem4:-1','向上移动','up'],['moveItem4:1','向下移动','down'],['deleteEntry4','移除歌曲','minusCircle']]);return true}
});

