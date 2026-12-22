/**
 * ui/nav.ts
 * 由 legacy/index.html 拆分：原行 4111-4153
 */
import { toLibrary } from '@/engine/core/actions';
import { updateSound } from '@/engine/core/audio-engine';
import { el, fire } from '@/engine/core/dom';
import { toneDirty } from '@/engine/core/tone';
import { homeApps } from '@/engine/data/home';
import { openLayer, setTools } from '@/engine/overlays/layer';
import { leaveQuick } from '@/engine/overlays/quick-sheet';
import { completeDesktop } from '@/engine/screens/desktop';
import { scene, state, view } from '@/engine/state/store';
import { trail } from '@/engine/ui/guide';
import { clearToast } from '@/engine/ui/kit';
import { drawOverlay, paint, saveScroll, syncView } from '@/engine/ui/render';

export function remember(){fire('leave',view());if(view()==='studio'&&scene().monitor){scene().monitor=false;updateSound()}saveScroll();state.orderEdit=false;state.overlay='';state.tools=false;clearToast();el('volHUD').classList.remove('shown')}
// 桌面组件直达子页时，补齐与功能导航相同的应用内路径。
function parentPages(id){
  return (trail[id]||[]).map(parent=>parent==='library'
    ?{id:parent,tab:['statsPage','ratings'].includes(id)?'collections':id==='flow'?'albums':'songs'}
    :{id:parent})
}
export function navigate(id,extra={},kind='forward'){
  if(id==='music'||id==='collections')return toLibrary(id==='collections'?'collections':null);
  if(id==='library'&&!extra.tab)extra.tab=state.lastTab||'songs';
  if(view()===id&&!['group','connection','library','shelf','fileManager','fmTarget'].includes(id)){closeOverlay();return}
  remember();
  if(view()==='home'||view()==='apps')state.stack.push(...parentPages(id));
  else if((id==='library'&&!('dir4' in extra))||(Object.hasOwn(homeApps,id)&&id!==view())){
    // 从其他应用打开新的首屏，旧应用由最近应用恢复。文件管理逐级进入时复用同一路由。
    state.stack=[{id:'home'}]
  }
  state.stack.push({id,...extra});paint(kind==='forward'&&id==='now'?'up':kind,true)
}
export function openDirect(id){
  if(id==='music')id='library';
  if(id==='collections'){state.lastTab='collections';id='library'}
  if(fire('direct',id))return;
  if(state.desk)completeDesktop(true);
  if(id==='home')state.flip=0;
  remember();state.off=false;state.locked=false;state.shutdown=false;
  const stack=[{id:'home'},...parentPages(id)];
  if(id!=='home')stack.push({id,...(id==='library'?{tab:state.lastTab||'songs'}:{})});
  state.stack=stack;paint('fade',true);
}
export function goHome(){
  if(state.desk)return completeDesktop(true);
  remember();state.stack=[{id:'home'}];paint('down',true);
}
// 按钮、按键和侧滑预览共用同一个目标。只有桌面自己的子页可以退回桌面。
export function backStack(){
  const page=scene(),folders=page['back4'];
  const folder=page.id==='library'&&page['tab']==='folders'&&folders?.at(-1);
  if(folder){
    // 音乐文件夹在同一页内逐级浏览。生成预览时不能提前消耗原来的路径。
    const parent={...page,dir4:folder.dir,y:folder.y,back4:folders.slice(0,-1)};
    return [...state.stack.slice(0,-1),parent]
  }
  const previous=state.stack.at(-2)?.id;
  if(!previous)return null;
  if((previous==='home'||previous==='apps')&&page.id!=='apps'&&page.id!=='homeCatalog')return null;
  return state.stack.slice(0,-1)
}
export function back(kind){
  if(state.locked&&!state.off&&state.overlay==='shutting4'){closeOverlay();return}

  if(state.locked||state.off)return;
  if(state.overlay){closeOverlay(true);return}
  if(fire('back',view()))return;
  if(state.desk&&view()==='home')return completeDesktop(false);
  if(view()==='studio'&&toneDirty())return openLayer('leaveTone');
  if(view()==='studio'&&scene().monitor){scene().monitor=false;updateSound()}
  if(state.tools){state.tools=false;setTools();return}
  const target=backStack();
  if(!target)return;
  remember();const old=view();state.stack=target;
  paint(kind||(['now','lyrics'].includes(old)?'down':'back'),true);
}
export function closeOverlay(animateClose=false,velocity=0){
  if(!state.overlay)return;
  if(animateClose&&state.overlay==='quick')leaveQuick(velocity);
  state.overlay='';drawOverlay();syncView();
}
