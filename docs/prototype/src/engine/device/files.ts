/**
 * device/files.ts
 * 由 legacy/index.html 拆分：原行 9365-9995
 */
import { $, esc, fmtHz, mmss, on } from '@/engine/core/dom';
import { audioFile, filePath, fileStem } from '@/engine/core/files';
import { validMediaPath4 } from '@/engine/core/queue-model';
import { isMarker4, stamp4 } from '@/engine/core/scan';
import { library } from '@/engine/data/demo-library';
import { icon, paths } from '@/engine/data/icons';
import { timedText } from '@/engine/data/tone-presets';
import { board, boardNote, diskPartitions, tfBlock, tfHere, tfReason, tfTitle, tfWritable } from '@/engine/device/board';
import { empty, row } from '@/engine/screens/library';
import { spokenExamples } from '@/engine/screens/spoken';
import { full, root } from '@/engine/stage/index';
import { cfg, scene, state, view } from '@/engine/state/store';
import { button4, hint4 } from '@/engine/ui/extensions';
import { cmd, cover, toast, volume } from '@/engine/ui/kit';
import { back } from '@/engine/ui/nav';
import { paint, routes } from '@/engine/ui/render';
import { topbar } from '@/engine/ui/screen-chrome';
import { importFiles, importing, readTextFile, safeArt } from '@/engine/core/files';
import { cancelBlend, incoming } from '@/engine/core/media-deck';
import { newQueue, setTrack } from '@/engine/core/playback';
import { invalidateLibrary4, parentPath4, scan4 } from '@/engine/core/scan';
import { changePeer } from '@/engine/core/usb';
import { byId } from '@/engine/data/demo-library';
import { chooseDisk, pauseForRemoval } from '@/engine/device/board';
import { afterLibraryPick } from '@/engine/overlays/quick-actions';
import { current } from '@/engine/state/store';
import { addActions, ask4, featurePage, fileInput4, input4, popup4, resetTop } from '@/engine/ui/extensions';
import { clearToast } from '@/engine/ui/kit';
import { navigate } from '@/engine/ui/nav';
import { category } from '@/engine/ui/prefs';

// An in-memory view of the card. Only this tree changes when files are organised.
// Original browser File objects, scanner paths, CUE IDs and queue references stay intact.
export const fileBox=(()=>{
 const nodes=new Map(),sources=new Map(),aliases=new WeakMap();
 let serial=0,sortKey=-1,loading=false;
 const title=n=>n.name,fold=s=>s.normalize('NFC').toLowerCase();
 const byName=new Intl.Collator('zh-CN',{numeric:true,sensitivity:'base'});
 const suffix=s=>s.lastIndexOf('.')>0?s.slice(s.lastIndexOf('.')):'';
 function unique(dir,name,folder=false){
  const ext=folder?'':suffix(name),base=name.slice(0,name.length-ext.length);
  let label=name,c=1;
  while(dir.names.has(fold(label)))label=base+' ('+(++c)+')'+ext;
  return label
 }
 function attach(n,dir){
  n.parent=dir.id;
  dir.children.add(n);
  if(!dir.trash)dir.names.set(fold(n.name),n)
 }
 function detach(n){
  const past=nodes.get(n.parent);
  past.children.delete(n);
  if(!past.trash)past.names.delete(fold(n.name))
 }
 function make(name,parent,data={}){
  const n={id:serial++,name,...data};
  if(parent){n.name=unique(parent,name,!!n.children);attach(n,parent)}
  nodes.set(n.id,n);return n
 }
 function directory(name,parent,meta={}){
  return make(name,parent,{children:new Set(),names:new Map(),...meta})
 }
 const root=directory('TF 卡'),bin=directory('最近删除',null,{trash:true});
 const locate=()=>nodes.get(scene().folderId)||root;
 const ancestors=n=>{const a=[];while(n){a.unshift(n);n=nodes.get(n.parent)}return a};
 const under=(n,dir)=>ancestors(n).includes(dir);
 const full=n=>ancestors(n).map(title).join(' / ');
 const visible=n=>cfg.showDemo||!n.example||!!n.children&&[...n.children].some(visible);
 const children=n=>[...n.children].filter(visible);
 function flatten(items,folders=false){
  const result=[],stack=items.slice().reverse();
  while(stack.length){
   const n=stack.pop();
   if(!n.children||folders)result.push(n);
   if(n.children)for(const child of children(n).reverse())stack.push(child)
  }
  return result
 }
 function makeSamples(){
  const songs=directory('音乐',root,{example:true,symbol:'musicSolid'});
  const books=directory('有声书',root,{example:true,symbol:'phones'});
  const podcasts=directory('播客',root,{example:true,symbol:'podcast'});
  for(const t of library){
   if(!t.demo)continue;
   let album=songs.names.get(fold(t.album));
   if(!album){
    album=directory(t.album,songs,{example:true,art:t});
    if(t.art!=null||t.pic)make('Cover.jpg',album,{kind:'photo',art:t,example:true})
   }
   const name=t.path.split('/').pop();
   make(name,album,{kind:'audio',art:t,tracks:[t],example:true});
   if(t.id==='d0t0')make(fileStem(name)+'.lrc',album,{kind:'text',example:true,
    text:timedText(t).map(l=>'['+mmss(l.time)+'] '+l.text).join('\n')})
  }
  for(const t of spokenExamples)make(t.title+'.m4a',t.spoken==='podcast'?podcasts:books,{kind:'audio',art:t,tracks:[t],example:true});
 }
 makeSamples();
 const drive=directory('OTG U 盘'),usbBin=directory('最近删除',null,{trash:true});
 const second=directory('OTG · 分区 2'),secondBin=directory('最近删除',null,{trash:true});
 const disks=[drive,second];
 const isRoot=n=>n===root||disks.includes(n);
 const volume=n=>{const top=ancestors(n)[0];return top===drive||top===usbBin?drive:top===second||top===secondBin?second:root};
 const trashFor=n=>volume(n)===drive?usbBin:volume(n)===second?secondBin:bin;
 const inBin=n=>!!ancestors(n)[0].trash;
 const partition=n=>diskPartitions().find(p=>p.name===(volume(n)===drive?'sda1':'sda2'));
 const visibleDisks=()=>disks.filter(d=>partition(d));
 const mounted=()=>diskPartitions().length>0;
 const external=n=>volume(n)!==root;
 const available=n=>!!n&&(external(n)?!!partition(n):tfHere());
 const writable=n=>available(n)&&(external(n)?!partition(n).readOnly:tfWritable());
 function canWrite(n){
  if(writable(n))return true;
  toast(!external(n)?tfBlock():available(n)?'此分区为只读':'U 盘已移除');return false
 }
 // The removable drive has a separate tree. Examples use existing artwork
 // and audio sketches. They never advertise invented space or capacity.
 const tracksOnDrive=[];
 for(const art of [4,2,6]){
  const disk=art===6?second:drive;
  const songs=library.filter(t=>t.demo&&t.art===art);
  if(!songs.length)continue;
  const dir=directory(songs[0].album,disk,{art:songs[0],example:true});
  for(const t of songs){
   make(t.path.split('/').pop(),dir,{kind:'audio',tracks:[t],art:t,example:true});
   if(disk===drive)tracksOnDrive.push(t.artist+' · '+t.title)
  }
  make('Cover.jpg',dir,{kind:'photo',art:songs[0],example:true})
 }
 make('试听曲目.txt',drive,{kind:'text',example:true,text:tracksOnDrive.join('\n')});

 const type=f=>audioFile(f)?'audio':/\.(jpe?g|png|webp)$/i.test(f.name)?'photo':
  /\.(txt|lrc|cue|m3u8?|log|srt|md)$/i.test(f.name)?'text':'other';
 const identity=f=>JSON.stringify([filePath(f),stamp4(f)]);
 const lookup=f=>aliases.get(f)||sources.get(identity(f));
 // Give identical relative names on two media different scanner identities.
 // File's bytes are immutable. This view does not request device write access.
 function driveFile(f,dest){
  const view=new File([f],f.name,{type:f.type,lastModified:f.lastModified});
  Object.defineProperty(view,'webkitRelativePath',{value:volume(dest).name+'/'+filePath(f)});
  return view
 }
 // The scanner and the music importer can hand us the same folder more than once.
 // Keep physical identity independent of the name shown in this file browser.
 function receive(list,dest=root,explicit=false){
  const result=[],paths=new Map();
  for(const input of list){
   const f=external(dest)?driveFile(input,dest):input;
   const path=filePath(f),parts=filePath(input).split('/');
   if(!validMediaPath4(path)||parts.some(p=>!p||p.startsWith('.'))||isMarker4(f.name))continue;
   let n=lookup(f);
   if(!n){
    const name=parts.pop();let dir=dest;
    if(!explicit&&!parts.length)parts.push('本地导入');
    let key='';
    for(const part of parts){
     key+='/'+part;
     const existing=paths.get(key)||dir.names.get(fold(part));
     dir=existing?.children&&!existing.example?existing:directory(part,dir);
     paths.set(key,dir)
    }
    n=make(name,dir,{file:f,kind:type(f),tracks:[]});sources.set(identity(f),n)
   }
   aliases.set(f,n);
   result.push(n)
  }
  return result
 }
 on('fileSelection',files=>{receive(files)});
 function linkMedia(){
  for(const n of sources.values())if(n.kind==='audio')n.tracks.length=0;
  for(const t of library){
   if(!t.sourceFile||t.demo)continue;
   const n=lookup(t.sourceFile);if(!n)continue;
   n.tracks.push(t)
  }
 }
 function describe(bytes){
  let i=0;
  while(bytes>=1024&&i<4){i++;bytes/=1024}
  return +(bytes.toFixed(i&&bytes<100?1:0))+' '+['B','KB','MB','GB','TB'][i]
 }
 const size=n=>n.children?flatten([n]).reduce((total,x)=>total+(x.file?.size||0),0):n.file?.size||0;
 const compare=(a,b)=>byName.compare(a.name,b.name);
 function ordered(items){
  const sizes=sortKey===2?new Map(items.map(n=>[n,size(n)])):null;
  if(sortKey===-1)return items.sort((a,b)=>Number(!!b.children)-Number(!!a.children)||Number(!!a.example)-Number(!!b.example)||a.id-b.id);
  return items.sort((a,b)=>Number(!!b.children)-Number(!!a.children)||
   (sortKey===2?sizes.get(b)-sizes.get(a):sortKey===1?-compare(a,b):sortKey===3?compare({name:suffix(a.name)},{name:suffix(b.name)}):0)||
   compare(a,b))
 }
 function shown(s,dir){
  if(s.query)return ordered(flatten(children(dir),true).filter(n=>fold(n.name).includes(fold(s.query))));
  return dir.trash?children(dir).reverse():ordered(children(dir))
 }
 const names=['名称','名称','大小','类型'];
 const types={audio:'音频',photo:'图片',text:'文本',other:'文件'};
 const ext=n=>suffix(n.name).slice(1).toUpperCase()||types[n.kind];
 const sound=n=>n.kind==='audio';
 const count=n=>children(n).length;
 const summarize=n=>{
  if(n.children)return count(n)+' 项';
  const t=n.tracks?.[0],parts=[];
  if(t)parts.push(n.tracks.length>1?n.tracks.length+' 轨':mmss(t.len));
  if(n.file)parts.push(describe(n.file.size));
  else if(t?.rate)parts.push(fmtHz(t.rate));
  else parts.push(types[n.kind]);
  return parts.join(' · ')
 };
 const fileList=items=>flatten(items).filter(sound);
 const realFiles=items=>items.filter(n=>n.file).map(n=>n.file);
 const byIdList=ids=>ids.map(id=>nodes.get(+id)).filter(Boolean);
 const chosen=()=>byIdList(scene().picked||[]);
 const labels=items=>items.length===1?'「'+items[0].name+'」':items.length+' 项';
 const destNow=()=>nodes.get(scene().targetId)||root;

 // Each entry keeps a numeric action ID. Arbitrary file names never become actions.
 const cardMark=`<svg class="fmCard" aria-hidden="true" viewBox="0 0 48 54">
  <path fill="#0751bd" d="M6 16 18 4H39Q43 4 43 8V48Q43 52 39 52H10Q6 52 6 48Z"/>
  <path fill="#298aff" d="M5 15 17 3H38Q42 3 42 7V46Q42 50 38 50H9Q5 50 5 46Z"/>
  <path fill="#0962de" d="M5 26H42V46Q42 50 38 50H9Q5 50 5 46Z"/>
  <path fill="#87cdff" d="M5 15 17 3H38Q42 3 42 7V8Q42 4 38 4H17.4L5 16Z"/>
  <path fill="#174d9d" d="M12 20V14L18 8H38V20Z"/>
  <path fill="#ffda80" d="M13 14 17 10V19H13ZM18.7 9H22V18H18.7ZM23.7 9H27V19H23.7ZM28.7 9H32V18H28.7ZM33.7 9H37V19H33.7Z"/>
  <path stroke="#d0ebff" stroke-width="2.6" stroke-linecap="round" d="M12 36V40M17 33V43M22 35V41M27 31V45M32 34V42M37 36V40"/>
 </svg>`;
 const driveMark=`<svg class="fmCard fmFlash" aria-hidden="true" viewBox="0 0 48 54">
  <path fill="#96acb9" d="M12 25V5Q12 2 15 2H33Q36 2 36 5V25Z"/>
  <path fill="#d4e2ea" d="M13.5 21V4H34.5V21Z"/>
  <path fill="#425466" d="M16 7H22V13H16ZM26 7H32V13H26Z"/>
  <rect x="7" y="17" width="34" height="35" rx="7" fill="#007c73"/>
  <rect x="7" y="17" width="34" height="33" rx="7" fill="#09af97"/>
  <path stroke="#4ae3be" stroke-width="2" d="M13 18.7H35"/>
  <path stroke="#d8fff5" stroke-width="2" stroke-linejoin="round" stroke-linecap="round" fill="none" d="M24 42V25M21 28 24 24 27 28M24 39 17 34V31M24 36 31 32V29"/>
  <circle cx="24" cy="42" r="2.6" fill="#e4fff6"/><circle cx="17" cy="31" r="2" fill="#e4fff6"/><rect x="29" y="27" width="4" height="4" rx=".8" fill="#e4fff6"/>
 </svg>`;
 function storage(dir){
  const slot=n=>{
   const external=n!==root,active=dir===n,live=available(n);
   const content=live?flatten(children(n)):[];
   const real=content.filter(item=>!item.example).length;
   const count=!external&&!tfWritable()?(board.exported?'已导出':!live?'未插卡':'只读'):!live?state.usbPeer==='disk'?'未识别':'未连接':
     external?partition(n).format.toUpperCase()+(writable(n)?'':' · 只读'):real?content.length+' 个文件':content.length?'示例 · '+content.length+' 项':'空';
   const name=external?'OTG'+(visibleDisks().length>1?' '+(n===drive?1:2):''):n.name;
   return `<button class="fmStorage ${external?'fmExternal':''}" aria-pressed="${active}" data-ready="${live}" data-act="fmVolume:${external?n===second?'usb2':'usb':'tf'}" aria-label="${esc(n.name+'，'+count)}">
     ${external?driveMark:cardMark}<span><b>${name}</b><small class="oneLine">${count}</small></span></button>`
  };
  return `<div class="fmVolumes${visibleDisks().length>1?' three':''}" role="group" aria-label="存储位置">${slot(root)}${(mounted()?visibleDisks():[drive]).map(slot).join('')}</div>`
 }
 function glyph(n){
  if(n.trash)return `<i class="fmBin"><svg width="25" height="25" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-linecap="round" stroke-width="1.85"><path d="M3 6h18M8.6 5.9V4.5Q8.6 3 10 3h4q1.4 0 1.4 1.5V6M5.4 6.4l.9 12Q6.5 21 9 21h6q2.5 0 2.7-2.6l.9-12M10 10l.3 7M14 10l-.3 7"/></svg></i>`;
  const artwork=n.art||n.tracks?.[0];
  if(artwork&&(n.children||n.kind==='photo'||n.kind==='audio'))
   return `<i class="fmThumb">${cover(artwork)}${n.children?icon('folder',16):''}</i>`;
  if(n.kind==='audio')return `<i class="fmThumb">${cover(null)}</i>`;
  if(n.children)return `<i class="fmFolder"><svg viewBox="0 0 44 38" aria-hidden="true">
   <path fill="#1184e8" d="M1 30V7Q1 2.6 5.5 2.6H16Q18 2.6 20 4.7L22 6.5H38Q43 6.5 43 11V30Z"/>
   <rect x="3.75" y="9" width="36.5" height="13" rx="2.7" fill="#e3f5ff"/>
   <path fill="#52bafe" d="M1 15Q1 11.5 4.5 11.5H39.5Q43 11.5 43 15V31Q43 35.5 38.5 35.5H5.5Q1 35.5 1 31Z"/>
   </svg>${n.symbol?icon(n.symbol,17):''}</i>`;
  const kind=n.kind==='text'&&/\.m3u8?$/i.test(n.name)?'libraryStack':({text:'listView',photo:'photo',audio:'musicSolid',other:'dashed'})[n.kind];
  return `<i class="fmDocument fm-${n.kind}">${icon(kind,20)}</i>`
 }
 function row(n,s,target=false){
  const binView=locate().trash,selecting=!!s.picked,selected=s.picked?.includes(n.id);
  const name=n.name,small=binView?('来自 '+(nodes.get(n.from)?.name||'TF 卡')):s.query?full(nodes.get(n.parent)):summarize(n);
  let indicator=icon('right',15);
  if(selecting)indicator=`<i class="fmCheck${selected?' checked':''}">${selected?icon('tick',15):''}</i>`;
  const dotted=!selecting&&!target&&!n.trash&&!n.children&&!binView;
  return `<div class="fmRow"><button data-act="${target?'fmTo':'fmOpen'}:${n.id}" ${selecting?'aria-pressed="'+!!selected+'"':''}>${glyph(n)}
   <span><b class="oneLine" dir="auto">${esc(name)}</b><small class="oneLine" dir="auto">${esc(small)}</small></span>
   ${dotted?'':indicator}</button>${dotted?cmd('fmMenu:'+n.id,'管理 '+name,'more',19):''}</div>`
 }
 function header(s,dir,total){
  if(s.picked)return `<div class="bar fmSelection"><button data-act="fmAll">${s.picked.length===total?'取消全选':'全选'}</button><h2>已选 ${s.picked.length} 项</h2><button data-act="fmCancel">取消</button></div>`;
  const name=s.query?'搜索结果':isRoot(dir)?'文件管理':dir.name;
  if(dir.trash)return topbar(name);
  return `<div class="bar fmHeader">${cmd('back','返回','back',23)}<h2 dir="auto">${esc(name)}</h2>
    ${cmd('fmSearch','搜索文件','search',20)}${cmd('fmMore','文件管理选项','more',21)}</div>`
 }
 function tools(s,dir,list){
  const sort=`<button class="fmSort" data-act="fmSort" aria-label="排序方式">${icon('sort',18)}${names[sortKey]||'默认排序'}${sortKey===1?' ↓':sortKey===0?' ↑':''}</button>`;
  const summary=s.query?`<button class="oneLine" data-act="fmSearch">“${esc(s.query)}” · ${list.length} 项</button>`:
   dir.trash?`<span>${list.length} 项</span>`:sort;
  const action=list.length?`<button data-act="fmSelect">选择</button>`:'';
  const buttons=isRoot(dir)&&!s.query?(external(dir)?cmd('fmEject','弹出 U 盘','ejectIO',19):'')+(writable(dir)?'<button data-act="fmImport">导入</button>':''):'';
  return `<div class="fmTools">${summary}${buttons}${action}</div>`
 }
 function footer(s,dir){
  const canPlay=chosen().some(n=>sound(n)||n.children&&fileList([n]).length),canEdit=s.picked.length>0&&writable(dir);
  const key=(act,name,sym,enabled)=>`<button data-act="${act}" ${enabled?'':'disabled'}>${icon(sym,18)}${name}</button>`;
  return `<div class="fmFoot">${dir.trash?key('fmRestore','恢复所选','undo',canEdit):
   key('fmPlay','播放','play',canPlay)+key('fmCopy','复制','copyFiles',s.picked.length>0)+key('fmMove','移动','folder',canEdit)+key('fmRemove','移除','minusCircle',canEdit)}</div>`
 }
 function empty(s,dir,target=false){
  const line=target?'没有子文件夹':s.query?'没有匹配的文件':dir.trash?'没有最近删除的项目':'文件夹为空';
  return `<div class="fmEmpty">${dir.trash?glyph(bin):icon(s.query?'search':'folder',37)}<b>${line}</b>
    ${target||dir.trash||!writable(dir)?'':s.query?button4('fmSearch','重新搜索'):button4('fmImport','导入文件','plus')}</div>`
 }
 function pathBar(dir,action){
  const path=ancestors(dir).slice(0,-1);
  if(!path.length)return '';
  return `<button class="fmPath" data-act="${action}">${icon('storage',17)}<span class="oneLine" dir="auto">${esc(path.map(title).join('  /  '))}</span>${icon('right',12)}</button>`
 }
 function volumeState(d){
  if(d===root)return `<button class="fmState" data-act="storageInfo">${icon(tfWritable()?'storage':'lock',17)}<span>${esc(tfWritable()?'样卡 · 本页可整理':tfTitle())}</span>存储详情 ${icon('right',14)}</button>`;
  return `<button class="fmState" data-act="usbStatus">${icon('usbPro',17)}<span>${esc(partition(d)?.path||'未挂载')}</span>${icon('right',14)}</button>`
 }
 routes.fileManager=()=>{
  linkMedia();
  const s=scene(),dir=locate(),list=available(dir)?shown(s,dir):[],home=isRoot(dir)&&!s.query;
  if(!available(dir)){
   s.list=[];
   return header(s,root,0)+'<div class="scroll fmScroll" data-touch="scroll">'+storage(root)+
    boardNote(tfTitle(),tfReason(),'storage')+button4(board.exported?'usb':'storageInfo',board.exported?'查看导出状态':'查看存储','storage')+'</div>'
  }
  const limit=s.limit||80;
  s.list=list.map(n=>n.id);
  const more=list.length>limit?button4('fmNext','更多项目 · 还有 '+(list.length-limit)+' 项','down'):'';
  const body=list.length?`<div class="fmList">${list.slice(0,limit).map(n=>row(n,s)).join('')}${more}</div>`:empty(s,dir);
  return header(s,dir,list.length)+`<div class="scroll fmScroll ${s.picked?'fmPicking':''}" data-touch="scroll">
   ${s.picked?'':home?storage(dir)+volumeState(dir):dir.trash?'':pathBar(dir,'back')}
   ${s.picked?'':tools(s,dir,list)}${body}
   ${home&&!s.picked?'<div class="fmList fmTrash">'+row(trashFor(dir),s)+'</div>':''}
   ${dir.trash&&list.length?hint4('可在本页关闭前恢复。电脑中的原件和音乐库都保持不变。'):''}
   </div>${s.picked?footer(s,dir):''}`
 };

 // Return top-level selections once, including when a search matches parent and child.
 function selection(arg){
  if(arg)return byIdList([arg]);
  const picked=chosen(),set=new Set(picked);
  return picked.filter(n=>!ancestors(n).slice(0,-1).some(x=>set.has(x)))
 }
 function finishSelection(){delete scene().picked;paint()}
 function changeName(item,parent){
  if(!canWrite(parent))return;
  const ext=item&&!item.children?suffix(item.name):'';
  const stem=item?item.name.slice(0,item.name.length-ext.length):'';
  const confirm=value=>{
   if(!canWrite(parent)||item&&item.parent!==parent.id)return;
   const text=value.trim().normalize('NFC'),name=text+ext;
   const clash=parent.names.get(fold(name));
   if(!text||/^[.]|[\\/:*?"<>|\u0000-\u001f]|[. ]$/.test(text)||new TextEncoder().encode(name).length>255)return toast('请输入有效名称');
   if(clash&&clash!==item)return toast('这里已有同名项目');
   if(item){
    parent.names.delete(fold(item.name));item.name=name;parent.names.set(fold(name),item)
   }else directory(name,parent);
   paint();toast(item?'已重命名':'已新建文件夹')
  };
  input4(item?'重命名'+(ext?' · '+ext:''):'新建文件夹',item?'输入新名称':'文件夹名称',stem,confirm,Math.max(80,stem.length))
 }
 // Copies get independent names, folders and trash entries. Their immutable
 // bytes and decoded media metadata can be shared without duplicating a large file.
 const copies=new Map();
 let origin=null;
 function copyHere(n,dest){
  if(n.children){
   const dir=directory(n.name,dest,{example:n.example,art:n.art,symbol:n.symbol});
   for(const child of children(n))copyHere(child,dir);
   return
  }
  const {id,parent,from,name,...props}=n;
  const duplicate=make(name,dest,props);
  if(n.file){
   if(!copies.has(n.file))copies.set(n.file,new Set());
   copies.get(n.file).add(duplicate)
  }
 }
 const readable=n=>available(n)||!!n.file&&[...(copies.get(n.file)||[])].some(available);
 const offline=t=>{
  if(!t?.sourceFile)return !tfHere()&&!!t?.demo;
  const n=lookup(t.sourceFile);
  return !!n&&!readable(n)
 };
 const queueFile=t=>origin?.base===state.base&&origin.files.get(t?.id);
 const detachedSource=t=>queueFile(t)?!available(queueFile(t)):offline(t);
 on('mediaOffline',offline);
 on('queueOffline',detachedSource);
 on('sourceUnavailable',t=>{
  if(detachedSource(t)){toast(queueFile(t)?external(queueFile(t))?'请重新接入 OTG U 盘':tfBlock():!tfHere()?tfBlock():'请重新接入 OTG U 盘');return true}
 });
 function refreshMedia(){
  for(const n of sources.values()){
   const path=filePath(n.file);
   if(!readable(n)){
    if(scan4.sources.get(path)===n.file)scan4.sources.delete(path)
   }else if(n.file.webkitRelativePath||external(n))scan4.sources.set(path,n.file)
  }
  invalidateLibrary4()
 }
 function switchVolume(medium){
  const s=scene(),d=medium==='usb'?visibleDisks()[0]||drive:medium==='usb2'?second:root;
  if(!available(d)&&d===root)return navigate('storageInfo');
  if(!available(d)&&state.usbPeer==='disk')return navigate('usbStatus');
  if(!available(d))return popup4('OTG · 未连接',[
   ['fmAttach','原厂 U 盘 · 模拟接入','usbPro'],['fmLegacy','常规 U 盘','storage'],['fmDual','双分区 U 盘','storage'],['fmUsb','USB 工作模式','settings']
  ]);
  if(view()==='fmTarget')s.targetId=d.id;
  else {s.folderId=d.id;delete s.picked;delete s.query;delete s.limit}
  resetTop()
 }
 function updateMounts(){
  // Remove inaccessible pages even when a popup, preview or destination is open.
  if(incoming&&detachedSource(byId.get(incoming.id)))cancelBlend();
  if(detachedSource(current()))pauseForRemoval();
  state.stack=state.stack.filter(s=>{
   if(s.id==='fileManager'&&!available(nodes.get(s.folderId)||root)){
    if(!isRoot(nodes.get(s.folderId)||root)||s.query)return false;
    s.folderId=available(root)?root.id:visibleDisks()[0]?.id||root.id;
    delete s.picked;delete s.limit;s.y=0
   }
   if(s.id==='fmTarget')return available(nodes.get(s.targetId))&&byIdList(s.moving).every(available);
   if(s.id==='fmPreview'||s.id==='fmInfo')return available(nodes.get(s.nodeId));
   return true
  });
  refreshMedia()
 }
 function handlePeer(old,id){
  if(old!=='disk'&&id!=='disk')return;
  if(id==='disk'&&scene().openDisk){
   const s=scene();delete s.openDisk;
   const disk=visibleDisks()[0];
   if(disk){
    if(view()==='fmTarget')s.targetId=disk.id;
    else s.folderId=disk.id;
    s.y=0
   }else navigate('usbStatus')
  }
  updateMounts()
 }
 on('mountsChanged',updateMounts);
 on('usbPeerChanged',handlePeer);
 addActions({
  fmAttach:()=>chooseDisk('stock',true),fmLegacy:()=>chooseDisk('legacy',true),fmDual:()=>chooseDisk('dual',true),
  fmUsb:()=>navigate('usb'),
  fmDrive:arg=>{
   const d=visibleDisks().find(n=>partition(n).name===arg)||visibleDisks()[0];
   if(d)navigate('fileManager',{folderId:d.id});
   else if(state.usbPeer==='disk')navigate('usbStatus');
   else navigate('fileManager',{folderId:root.id})
  },
  fmEject:()=>{
   if(!mounted())return;
   changePeer('')
  },
  fmVolume:switchVolume
 });
 function moveHere(n,dest){
  detach(n);n.name=unique(dest,n.name,!!n.children);attach(n,dest)
 }
 function recover(items){
  if(!items.every(canWrite))return;
  for(const n of items){
   if(!nodes.get(n.parent)?.trash)continue;
   const prev=nodes.get(n.from);
   moveHere(n,prev&&!inBin(prev)&&volume(prev)===volume(n)?prev:volume(n));delete n.from
  }
  finishSelection();toast('已恢复 '+items.length+' 项')
 }
 function moveToBin(items){
  if(!items.length||!items.every(canWrite))return;
  ask4('移至最近删除？','仅从文件管理移除这 '+items.length+' 项。不会改动原文件或曲库。','移除',()=>{
   if(!items.every(canWrite))return;
   for(const n of items){
    const trash=trashFor(n);n.from=n.parent;detach(n);attach(n,trash)
   }
   finishSelection();toast('已移至最近删除',()=>recover(items))
  })
 }
 function pickTarget(items,id=volume(locate()).id,copy=false){
  if(!items.length||!copy&&!items.every(canWrite))return;
  navigate('fmTarget',{targetId:id,copy,moving:items.map(n=>n.id)})
 }
 function backToSource(done){
  while(state.stack.at(-1).id==='fmTarget')state.stack.pop();
  if(done)delete scene().picked;
  paint('back',true)
 }
 routes.fmTarget=()=>{
  const d=destNow(),items=byIdList(scene().moving);
  const list=ordered(children(d).filter(n=>n.children&&!items.includes(n)));
  const mode=scene().copy?'复制':'移动';
  const allowed=writable(d)&&(scene().copy||items.every(writable)&&items.some(n=>n.parent!==d.id));
  return `<div class="bar fmHeader">${cmd('back','上一级','back',23)}<h2>${mode}到</h2>${writable(d)?cmd('fmNew','新建文件夹','plus',21):'<span></span>'}${cmd('fmAbort','取消'+mode,'close',18)}</div>
   <div class="scroll fmScroll fmPicking" data-touch="scroll">
    ${isRoot(d)?storage(d):''}<div class="fmWhere"><b dir="auto">${esc(full(d))}</b><small class="oneLine">${esc(mode+' '+labels(items))}</small></div>
    ${list.length?'<div class="fmList">'+list.map(n=>row(n,scene(),true)).join('')+'</div>':empty(scene(),d,true)}</div>
   <div class="fmFoot"><button data-act="fmCommit" ${allowed?'':'disabled'}>${allowed?mode+'到这里':!writable(d)?'存储只读':!scene().copy&&!items.every(writable)?'来源只读':'已在此文件夹'}</button></div>`
 };
 function commit(){
  const d=destNow(),copy=scene().copy,items=byIdList(scene().moving).filter(n=>copy||n.parent!==d.id);
  if(!canWrite(d)||!copy&&!items.every(canWrite))return;
  if(items.some(n=>!available(n)))return toast('请先接入 U 盘');
  if(!items.length||items.some(n=>under(d,n)))return toast('无法移到这里');
  if(copy){
   items.forEach(n=>copyHere(n,d));refreshMedia();backToSource(true);toast('已复制 '+items.length+' 项到'+d.name);return
  }
  const clashes=new Set(d.names.keys());
  for(const n of items){
   if(clashes.has(fold(n.name)))return toast('存在同名项目，请先重命名');
   clashes.add(fold(n.name))
  }
  items.forEach(n=>moveHere(n,d));refreshMedia();backToSource(true);toast('已移动 '+items.length+' 项')
 }
 // Media decoding uses the player's existing import path, including CUE slices.
 // A background import never takes over playback or resets the current queue.
 async function indexFiles(files){
  if(!files.length)return true;
  if(importing||scan4.job||loading){toast('正在读取，请稍候');return false}
  const here=scene();
  const job={done:0,cancelled:false};
  loading=true;toast('正在读取文件…',null,30000);
  try{
   await importFiles(files,'',job);linkMedia();
   if(scene()!==here||state.off||state.locked)return false;
   clearToast();return true
  }finally{loading=false}
 }
 function withSidecars(files){
  const parents=new Set(files.map(f=>parentPath4(filePath(f))));
  const side=[];
  for(const n of sources.values())if(n.file&&readable(n)&&!inBin(n)&&/\.(jpe?g|png|webp|txt|lrc|cue)$/i.test(n.file.name)&&parents.has(parentPath4(filePath(n.file))))side.push(n.file);
  return [...files,...side]
 }
 async function play(items,focus=null){
  if(!items.every(available))return toast('存储已移除');
  const tracks=fileList(items);
  if(!tracks.length)return toast('没有可播放的音频');
  const pending=realFiles(tracks.filter(n=>!n.tracks.length));
  if(pending.length&&!await indexFiles(withSidecars(pending)))return;
  if(!tracks.every(available))return toast('存储已移除');
  const orderedTracks=focus?byIdList(scene().list).filter(sound):tracks;
  const ids=[...new Set(orderedTracks.flatMap(n=>n.tracks.map(t=>t.id)))];
  const first=focus?focus.tracks[0]?.id:ids[0];
  if(!first)return toast('此音频无法播放');
  const source=items.length===1&&items[0].children?items[0].name:locate().name;
  delete scene().picked;
  newQueue(ids,source,first);
  const files=new Map();
  for(const n of orderedTracks)for(const t of n.tracks)files.set(t.id,n);
  if(focus)for(const t of focus.tracks)files.set(t.id,focus);
  origin={base:state.base,files};
  setTrack(first,true);afterLibraryPick()
 }
 async function importHere(files){
  if(view()!=='fileManager')return;
  const dir=locate();
  if(dir.trash||!canWrite(dir))return;
  const before=nodes.size;
  const received=receive(files,dir,true);
  if(!received.length)return toast('没有可导入的项目');
  if(nodes.size===before)return toast(received.some(inBin)?'可在「最近删除」中恢复':'文件已经存在');
  for(const n of received)if(n.file.webkitRelativePath||external(n))scan4.sources.set(filePath(n.file),n.file);
  paint();
  if(cfg.scanMode===1&&!await indexFiles(realFiles(received)))return;
  if(view()==='fileManager'&&locate()===dir){paint();toast('已导入 '+received.length+' 个文件')}
 }
 fileInput4('fmPick','',true,importHere);
 const picker=fileInput4('fmFolder','',true,importHere);
 picker.webkitdirectory=true;
 function more(n){
  if(!available(n)||n.trash)return;
  if(nodes.get(n.parent)?.trash)return popup4(n.name,[['fmRestore:'+n.id,'恢复','undo'],['fmInfo:'+n.id,'信息','info']]);
  const options=[];
  if(sound(n)||n.children&&fileList([n]).length)options.push(['fmPlay:'+n.id,n.children?'播放全部':'播放','play']);
  options.push(['fmRename:'+n.id,'重命名','keyboard'],['fmCopy:'+n.id,'复制','copyFiles'],['fmMove:'+n.id,'移动','folder'],['fmInfo:'+n.id,'信息','info'],['fmRemove:'+n.id,'移至最近删除','minusCircle']);
  popup4(n.name,writable(n)?options:options.filter(([act])=>/^fm(Play|Copy|Info):/.test(act)))
 }
 function open(n){
  if(!available(n))return;
  const s=scene();
  if(s.picked){
   s.picked=s.picked.includes(n.id)?s.picked.filter(id=>id!==n.id):s.picked.concat(n.id);
   paint();return
  }
  if(nodes.get(n.parent)?.trash)return more(n);
  if(n.children)return navigate('fileManager',{folderId:n.id});
  if(sound(n))return play([n],n);
  if(['text','photo'].includes(n.kind))return preview(n);
  navigate('fmInfo',{nodeId:n.id})
 }
 on('hold',b=>{
  if(view()!=='fileManager'||scene().picked)return;
  const a=b?.dataset.act||'';
  if(a.startsWith('fmOpen:')&&!nodes.get(+a.slice(7))?.trash){more(nodes.get(+a.slice(7)));return true}
 });
 on('back',id=>{if(id==='fileManager'&&scene().picked){finishSelection();return true}});
 addActions({
  fmOpen:i=>open(nodes.get(+i)),fmMenu:i=>more(nodes.get(+i)),
  fmImport:()=>canWrite(locate())&&popup4('导入到'+locate().name,[['fmPick','选择文件','import'],['fmFolder','选择文件夹','folder']]),
  fmMore:()=>{
   const actions=[];
   if(!scene().query&&writable(locate()))actions.push(['fmNew','新建文件夹','plus'],['fmImport','导入文件或文件夹','import']);
   if(scene().list.some(i=>sound(nodes.get(i))))actions.push(['fmPlayHere','播放当前列表','play']);
   if(scene().list.length)actions.push(['fmSelect','选择项目','tick']);
   if(external(locate()))actions.push(['fmEject','弹出 U 盘','ejectIO']);
   actions.push(['storageInfo','存储与保护','storage'],['fmSort','排序方式','sort']);
   if(available(locate()))actions.push(['fmInfo:'+locate().id,'信息','info']);
   popup4(locate().name,actions)
  },
  fmSearch:()=>input4('搜索文件','文件名或扩展名',scene().query||'',value=>{
   if(!value)return toast('请输入搜索内容');
   if(scene().query){scene().query=value;scene().limit=80;resetTop()}
   else navigate('fileManager',{folderId:locate().id,query:value})
  }),
  fmSort:()=>popup4('排序方式',['默认排序','名称 · 升序','名称 · 降序','大小 · 从大到小','文件类型'].map((v,i)=>['fmOrder:'+(i-1),v,'',i-1===sortKey])),
  fmOrder:i=>{sortKey=+i;scene().limit=80;resetTop()},
  fmNext:()=>{scene().limit=(scene().limit||80)+80;paint()},
  fmNew:()=>changeName(null,view()==='fmTarget'?destNow():locate()),
  fmRename:i=>{const n=nodes.get(+i);changeName(n,nodes.get(n.parent))},
  fmSelect:()=>{scene().picked=[];paint()},
  fmCancel:finishSelection,
  fmAll:()=>{const s=scene();s.picked=s.picked.length===s.list.length?[]:s.list.slice();paint()},
  fmRemove:i=>moveToBin(selection(i)),fmRestore:i=>recover(selection(i)),
  fmCopy:i=>pickTarget(selection(i),volume(locate()).id,true),fmMove:i=>pickTarget(selection(i)),fmAbort:()=>backToSource(false),
  fmTo:i=>pickTarget(byIdList(scene().moving),+i,scene().copy),fmCommit:commit,
  fmInfo:i=>navigate('fmInfo',{nodeId:+i}),
  fmPlay:i=>play(selection(i)),fmPlayHere:()=>play(byIdList(scene().list).filter(sound))
 });

 async function preview(n){
  const here=scene();
  if(n.kind==='text'){
   const text=n.file?await readTextFile(n.file):n.text;
   if(here!==scene())return;
   navigate('fmPreview',{nodeId:n.id,content:text.slice(0,32768),partial:text.length>32768})
  }else{
   if(n.file){
    if(n.file.size>12*1024*1024)return toast('图片大于 12 MB，无法预览');
    if(!n.url)n.url=safeArt(new Uint8Array(await n.file.arrayBuffer()));
    if(!n.url)return toast('图片无法读取');
    const img=new Image();img.src=n.url;
    try{await img.decode()}catch{return toast('图片无法读取')}
   }
   if(here===scene())navigate('fmPreview',{nodeId:n.id})
  }
 }
 routes.fmPreview=()=>{
  const s=scene(),n=nodes.get(s.nodeId);
  const inner=n.kind==='photo'?(n.art?cover(n.art,'fmPicture'):`<img class="fmPicture" alt="${esc(n.name)}" src="${esc(n.url)}">`):
    `<div class="fmText" dir="auto">${esc(s.content||'空文件')}</div>${s.partial?hint4('预览仅显示前 32,768 个字符。'):''}`;
  return topbar(n.name,cmd('fmInfo:'+n.id,'文件信息','info',21))+`<div class="scroll fmScroll fmPreview" data-touch="scroll">${inner}</div>`
 };
 routes.fmInfo=()=>{
  const n=nodes.get(scene().nodeId);
  const files=flatten([n]),local=realFiles(files),bytes=size(n),audio=files.filter(sound).length;
  const line=(key,value)=>`<div class="fmDetail"><b>${esc(key)}</b><span dir="auto">${esc(value)}</span></div>`;
  const usage=local.length?line(n.file?'大小':'本地大小',describe(bytes)):'';
  const t=n.tracks?.[0];
  const audioInfo=t?line('时长',mmss(t.albumDuration||t.len))+
   (t.rate?line('音频规格',[t.bits?t.bits+' bit':'',fmtHz(t.rate)].filter(Boolean).join(' · ')):''):'';
  const rows=(n.children?line('包含',files.length+' 个文件'+(audio?' · '+audio+' 个音频':'')):line('格式',ext(n)))+
   usage+audioInfo+(n.file?.lastModified?line('修改日期',new Date(n.file.lastModified).toLocaleDateString('zh-CN')):'')+
   (n.parent!==undefined?line(nodes.get(n.parent)?.trash?'原位置':'位置',full(nodes.get(n.from??n.parent))):'')+
   (n.file&&n.name!==n.file.name?line('原文件名',n.file.name):'');
  return featurePage('信息',`<div class="fmInfo">${n===root?cardMark:disks.includes(n)?driveMark:glyph(n)}<strong dir="auto">${esc(n.name)}</strong></div>`+
   category('',rows)+hint4(n.example?'内置示例用于演示浏览和播放，不计入本地大小。':'仅统计本页读取的本地文件。整理结果在本次打开网页期间有效，原件保持不变。'),'','fmInfoBody')
 };
 return {root,bin,drive,usbBin,second,readOnly:n=>!writable(n),diskPlaying:()=>{const n=queueFile(current())||current()?.sourceFile&&lookup(current().sourceFile);return !!(state.playing&&n&&external(n))}}
})();

