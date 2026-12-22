/**
 * stage/index.ts
 * 由 legacy/index.html 拆分：原行 12975-13202
 */
import { onHardware, power, tap } from '@/engine/core/actions';
import { signalUse } from '@/engine/core/device-tick';
import { $, $$, el, fire, mmss, pages } from '@/engine/core/dom';
import { gesture, stopFling, up } from '@/engine/core/gestures';
import { elapsed, seek, step, toggle } from '@/engine/core/playback';
import { askShut4 } from '@/engine/core/power';
import { tapBlank } from '@/engine/core/system-prefs';
import { setUsbPeer, usbFits } from '@/engine/core/usb';
import { icon } from '@/engine/data/icons';
import { prefRoutes, prefTable } from '@/engine/data/options';
import { board, isPlan } from '@/engine/device/board';
import { renderPod4 } from '@/engine/device/pod';
import { holdPlay4, layoutRemote4, sizeRemote4, wheel4 } from '@/engine/device/remote';
import { commitList } from '@/engine/overlays/lists';
import { boardSpace7 } from '@/engine/review/board';
import { showStartup } from '@/engine/screens/startup';
import { cfg, scene, state, view } from '@/engine/state/store';
import { swKey } from '@/engine/ui/app-switcher';
import { launchDemo, showGuide } from '@/engine/ui/guide';
import { tryPages5 } from '@/engine/ui/help-content';
import { clearToast, toast } from '@/engine/ui/kit';
import { back, closeOverlay, goHome, openDirect } from '@/engine/ui/nav';
import { attachPrefs } from '@/engine/ui/prefs';
import { paint } from '@/engine/ui/render';
import { savePrefs } from '@/engine/core/save';

export const materials=[
 ['月岩银','#d1d1d0','#eeeeec','#989895','#545552','#fff'],
 ['石墨黑','#404144','#66676b','#1b1c1f','#101010','#9d9ea2'],
 ['松石绿','#789487','#a3bbae','#466258','#2a3431','#c9d7cc'],
 ['日落橙','#e57238','#ffaf69','#b5491d','#7b3114','#ffdbb4']
];
export const keys=[
 ['volup','音量 +','left',136,64],['voldown','音量 −','left',204,64],
 ['power','锁屏','right',83,49],['prev','上一首','right',182,54],['play','播放 / 暂停','right',241,54],['next','下一首','right',300,54]
];
export const jumps=[['home','主屏','home'],['library','音乐','library'],['now','播放','player'],['lyrics','歌词','lyrics'],['queue','队列','queue'],['sound','音效','sliders'],['settings','设置','settings']];
export const root=document.documentElement;
export let fitMode='fit',screenScale=1;
export const setScreenScale=(v)=>{screenScale=v};
export const bare=()=>document.body.classList.contains('bare');
export function showScreen(only,notify=true){
  if(state.off)power();
  if(gesture)up({pointerId:gesture.id},true);
  openSizes(false);document.body.classList.toggle('bare',only);sizeDeck();
  if(only&&notify)toast('长按底部横条或按 Esc 退出',null,2300);
  else clearToast();
}
export function chooseMaterial(index){
  cfg.metal=index;if(wheel4.embedded)renderPod4();const m=materials[index];
  ['--rim','--trim','--low','--cast','--peak'].forEach((v,i)=>root.style.setProperty(v,m[i+1]));
  el('metalname').textContent=m[0];
  $$('.disk').forEach((b,i)=>b.setAttribute('aria-pressed',String(i===index)));
}
export function sizeDeck(){
  const box=el('table').getBoundingClientRect();
  const winW=window.innerWidth,winH=window.innerHeight;
  if(bare()){
    screenScale=Math.min(box.width/320,box.height/480);
    root.style.setProperty('--scale',screenScale);return
  }
  sizeRemote4(box);
  const reserved=boardSpace7(),liveWidth=box.width-reserved;
  root.style.setProperty('--bench-offset',reserved/2+'px');
  const maxWidth=winW<590?liveWidth-32:liveWidth-46;
  const fit=Math.max(.1,Math.min((box.height-(winH<700?14:34))/584,maxWidth/410,1.55));
  const real=46*96/25.4/320*cfg.cal;
  const max=Math.min((box.height-4)/584,(liveWidth-25)/410);
  screenScale=fitMode==='fit'?fit:Math.min(max,fitMode==='px'?1:real);
  layoutRemote4(box);root.style.setProperty('--scale',screenScale);
  const keyWidth=(liveWidth-410*screenScale)/2;
  el('deck').classList.toggle('tight',keyWidth<screenScale*180||!cfg.showHints||screenScale<.77);
  root.style.setProperty('--ruler-w',(40*96/25.4*cfg.cal)+'px');
  el('scaleTxt').textContent=fitMode==='fit'?'适应窗口':fitMode==='px'?(max<1?'原型像素 · 缩小':'原型像素'):(max<real?'窗口过小':'实物大小');
  if(!el('sizes').hidden){const n=el('fitPct');if(n)n.textContent=Math.round(fit*100)+'%'}
}
export function initStage(){
  $$('[data-ic]').forEach(n=>n.innerHTML=icon(n.dataset.ic,n.dataset.ic==='up'?14:19));
  el('side').innerHTML=keys.map(([id,label,k,y,h])=>`<button aria-label="${label}" data-ui="key-${id}" class="key ${k} ${id}" style="--y:${y}px;--long:${h}px"><span class="keycap"></span><span class="keyhint"><i class="trace"></i>${label}</span></button>`).join('');
  el('views').innerHTML=jumps.map(([id,txt,g])=>`<button data-page="${id}" data-ui="jump-${id}">${icon(g,18,1.85)}<span>${txt}</span></button>`).join('');
  el('metals').innerHTML=materials.map(([label,col,hi,lo],i)=>`<button class="disk" aria-label="${label}" title="${label}" data-ui="metal-${i}"><b style="background:linear-gradient(130deg,${hi},${col} 50%,${lo})"></b></button>`).join('');
  chooseMaterial(cfg.metal);
  window.addEventListener('resize',sizeDeck);
  if(window.ResizeObserver)new ResizeObserver(sizeDeck).observe(el('table'));
  sizeDeck();paint()
}
export const launchParams=new URLSearchParams(location.search),deepLink=launchParams.get('page');
/**
 * 启动首帧。React 挂载机身后由 App 调用，确保 #screen / #pages 等节点已存在，
 * 也避免模块循环依赖在求值阶段就触发渲染。
 */
export function bootEngine(){
  initStage();fire('ready');
  if(!deepLink)showStartup();
  if(deepLink&&tryPages5.has(deepLink)){
   // Gallery links can select a paused sample or a session-only USB fixture.
   // Keep preview-only storage separate. Never dispatch actions supplied by a URL.
   const sample=launchParams.get('sample');
   if(sample==='sunset'&&(deepLink==='home'||deepLink==='lockView'))launchDemo('coverDemo');
   const dual=sample==='dual'&&deepLink==='fileManager'&&isPlan()&&usbFits('disk');
   if(dual||(sample==='stock'&&deepLink==='usbStatus'&&!isPlan())){
    if(dual)board.card='observed';
    board.disk=sample;setUsbPeer('disk')
   }
   launchDemo(deepLink);
   if(dual)tap('fmDrive:sda1');
   const item=launchParams.get('item'),table=prefTable();
   const hit=item&&table[deepLink]?.blocks?.some(b=>b.rows.some(r=>(r.id||r.k)===item));
   if(hit&&prefRoutes.includes(view())){scene().reveal=item;attachPrefs(pages.lastElementChild)}
  }
  else if(deepLink==='home')openDirect('home');
  else if(deepLink==='guide')queueMicrotask(()=>showGuide('guide'));

  if(launchParams.has('screen'))showScreen(true,false);
  el('blank').addEventListener('click',tapBlank);
}

export function openSizes(force){
  const panel=el('sizes'),show=force??panel.hidden;
  panel.hidden=!show;$('.scaleBtn').setAttribute('aria-expanded',show);
  if(!show)return;
  const item=(id,label,desc)=>`<button class="opt ${fitMode===id?'is':''}" data-ui="size-${id}">${fitMode===id?icon('tick',17):'<i style="width:17px"></i>'}${label}<span ${id==='fit'?'id="fitPct"':''}>${desc}</span></button>`;
  panel.innerHTML=`<strong>真机 · 480 × 720</strong><p>原型 320 × 480 · 1.5 倍映射</p>${item('fit','适应窗口','')+item('px','原型像素','1 px = 1 CSS px')+item('real','实物大小','按实测尺寸')}
    ${fitMode==='real'?`<div class="cal"><div>用尺子把下方刻度调至 40 mm</div><div class="ruler"></div><div class="steps"><button data-ui="cal-out" aria-label="校准缩小">${icon('minus',17)}</button><input aria-label="校准实物尺寸" id="calibration" type="range" min="50" max="172" step="0.5" value="${cfg.cal*100}"><button data-ui="cal-in" aria-label="校准放大">${icon('plus',17)}</button></div><p>对齐后，屏幕宽 46 mm、高 69 mm。缩放网页或更换显示器后需重新校准。</p></div>`:''}
    <button class="opt" data-ui="bare">${icon('expand',17)}只看屏幕<span>长按底部横条退出</span></button>
    <button class="opt" data-ui="labels">${icon(cfg.showHints?'tick':'minus',17)}标注实体键<span>${cfg.showHints?'开':'关'}</span></button>`;
  sizeDeck()
}
export const guides=[
 ['back','返回与主屏','从左边缘右滑逐级返回，最多回到应用首屏。从底边上滑松手回主屏。主屏中间上滑看全部应用，从顶部下拉打开控制中心。'],
 ['swipe','最近应用','从底边上滑停顿，左右滑动浏览，轻点卡片继续。上划卡片关闭它，轻点空白处回主屏。沿底边横滑可快速切换应用。'],
 ['grid4','主屏自己排','长按图标或空位开始编辑。点加号选择小组件、应用或快捷方式，再点要放的位置。轻点两格交换，拖到屏幕边缘可以跨页。点减号只移除入口。'],
 ['sliders','控制中心','从顶边下拉。点蓝牙或 Wi-Fi 开关，长按进入设备或网络列表。点歌名回到播放页，长按打开队列。'],
 ['library','选歌与插播','音乐里的五个标签分别记住位置。拖动右侧索引找首字母，左滑一首歌安排下一首，长按可以加入歌单。'],
 ['swipe','听一首歌','左右滑封面换歌，上滑看歌词。轻点封面调播放顺序或音效。爱心收藏，长按爱心打分，点同一颗星取消。'],
 ['eq','定位到某一秒','拖动波形预览时间。按住往上移约一指宽，定位速度降至 1/5，再往上降到 1/20。松手后跳转。'],
 ['wheel','iPod 模式','沿圆环拖动或滚动鼠标，中键确认，MENU 返回。播放时转动调音量，点中键后转动可预览进度，再点确认。长按中键打开当前选项。听书时左右滑动上方内容可以快进和回退。'],
 ['wavePro','听感调校','下拉控制中心，长按「听感」进入调校，调好后轻点可开关。点顶部名称选预设。点「8 秒」循环本段，切换调前和调后。点参数名可逐级微调。右上角可保存、分享或转到 PEQ。'],
 ['curve','均衡器','五段、参数与十段均衡器共用一个入口。参数页可以拖动曲线上的点，点频率、增益或 Q 值精调，试听后点应用。'],
 ['panelPro','编辑控制中心','设置 → 外观与显示 → 控制中心。点按替换，拖动换位，点「试用」预览。也可从控制中心长按右上角齿轮进入。'],
 ['battery','电量统计','设置 → 通用 → 电池与关机。拖动日用量图选日期，下方分时图可筛选用电详情。数据为模拟。'],
 ['usbPro','USB 连接','设置 → 通用 → USB 工作模式。点 USB-C 模拟接入电脑、手机、U 盘、外接解码器或电源。'],
 ['lampIO','电源键指示灯','通用 → LED 指示灯。点色块临时试亮，切歌和充电会自动更新右侧灯色。'],
 ['phones','输出与解码','在播放设置里切换模拟接口。3.5 mm 可选 PO 或 LO。NOS 开启时会保留原来的滤波选择。USB Audio 和同轴还能演示 DSD 传输。'],
 ['repeat','复读与倍速','在播放设置的播放界面中开启需要的快捷键。点 A–B 标记起点，再点一次标记终点。长按可清除标记。'],
 ['import','导入自己的音乐','将音乐直接拖入窗口，或打开设置中的曲库与备份。同名歌词、封面、CUE、M3U 可一并导入。关闭页面后需要重新选择本地音频。'],
 ['keyboard','键盘控制','空格播放或暂停，← → 切歌，↑ ↓ 调音量，L 锁屏或唤醒，H 回主屏，Esc 返回。']
];
export function flash(key){
  const elKey=$('[data-ui="key-'+key+'"]');if(!elKey)return;
  elKey.classList.add('pushed');setTimeout(()=>elKey.classList.remove('pushed'),150);
}
export async function full(){
  try{
    if(document.fullscreenElement)await document.exitFullscreen();
    else if(root.requestFullscreen)await root.requestFullscreen();
    else document.body.classList.toggle('focusMode')
  }catch{document.body.classList.toggle('focusMode')}
  updateFull()
}
export function updateFull(){
  const is=!!document.fullscreenElement||document.body.classList.contains('focusMode');
  el('full').innerHTML=icon(is?'shrink':'expand',19);el('full').setAttribute('aria-label',is?'退出全屏':'全屏预览');sizeDeck()
}
document.addEventListener('fullscreenchange',updateFull);
export let holdAction=null,ignoreSideClick=false;
export function endHold(){clearTimeout(holdAction);clearInterval(holdAction)}
el('side').addEventListener('pointerdown',e=>{
  const node=e.target.closest('.key');if(!node)return;
  const key=node.dataset.ui.slice(4);endHold();ignoreSideClick=false;
  node.setPointerCapture(e.pointerId);
  signalUse();
  if(key==='next'||key==='prev'){
    holdAction=setTimeout(()=>{
      ignoreSideClick=true;
      if(state.shutdown||state.locked&&cfg.lockKeys)return;
      let times=0;
      const skip=()=>{if(state.shutdown||state.locked&&cfg.lockKeys)return;
        const f=(key==='prev'?-1:1)*(times++>=6?12:4);
        seek(elapsed()+f);if(!state.off)toast((f<0?'快退 ':'快进 ')+mmss(elapsed()),null,640)
      };
      skip();holdAction=setInterval(skip,255)
    },480);return
  }
  const held=key==='power'||key==='play';
  if(key.startsWith('vol')||held)holdAction=setTimeout(()=>{
    ignoreSideClick=true;
    if(held){
      if(state.off||state.locked){if(key==='power')power();return}
      if(key==='power')askShut4();else holdPlay4()
    }else{
      onHardware(key);holdAction=setInterval(()=>onHardware(key),145)
    }
  },held?(key==='power'?800:700):450)
});
el('side').addEventListener('contextmenu',e=>e.preventDefault());
window.addEventListener('pointerup',endHold);
window.addEventListener('pointercancel',endHold);
window.addEventListener('blur',()=>{endHold();if(gesture)up({pointerId:gesture.id},true)});
el('help').addEventListener('click',e=>{if(e.target===el('help'))el('help').close()});
document.addEventListener('pointerdown',e=>{
  if(!e.target.closest('#measure')&&!el('sizes').hidden)openSizes(false)
},{capture:true});
document.addEventListener('click',e=>{
  const target=e.target.closest('[data-ui]');if(!target)return;
  const v=target.dataset.ui,[act,arg]=v.split('-');
  if(act==='jump'){stopFling();launchDemo(arg)}
  else if(act==='key'){
    if(!ignoreSideClick||!e.detail)onHardware(arg);
    ignoreSideClick=false
  }else if(act==='metal'){chooseMaterial(+arg);savePrefs();if(el('help').open)showGuide()}
  else if(act==='bare')showScreen(true);
  else if(act==='full')full();
  else if(act==='guide')showGuide();

  else if(act==='close')el('help').close();
  else if(act==='size'){
    if(arg){fitMode=arg;sizeDeck();openSizes(arg==='real')}else openSizes()
  }else if(act==='cal'){
    const n=el('calibration');
    n.value=+n.value+(arg==='in'?.5:-.5);cfg.cal=+n.value/100;savePrefs();sizeDeck()
  }else if(act==='labels'){cfg.showHints=!cfg.showHints;savePrefs();openSizes(false);sizeDeck()}
  else if(act==='load')el('files').click()
});
el('sizes').addEventListener('input',e=>{
  if(e.target.id==='calibration'){cfg.cal=+e.target.value/100;savePrefs();sizeDeck()}
});
document.addEventListener('keydown',e=>{
  if(e.target.closest('#boardPanel,#panelButton')&&[' ','Enter','Escape','ArrowUp','ArrowDown','ArrowLeft','ArrowRight'].includes(e.key))return;
  if(el('help').open||e.ctrlKey||e.metaKey||e.altKey||e.isComposing)return;
  if(e.target.matches('textarea,select,video,audio'))return;
  if(e.target.matches('input')){
    if(e.target.id==='form4'){if(e.key==='Enter'||e.key==='Escape'){e.preventDefault();tap(e.key==='Enter'?'submit4':'close')}return}
    if(e.target.id==='valTone'||e.target.id==='peqName'){
      if(e.key==='Escape'){e.preventDefault();closeOverlay()}
      if(e.key==='Enter'){e.preventDefault();tap(e.target.id==='valTone'?'exactDone':'saveTName')}
      return
    }
    if(e.target.id==='playlistName'){
      if(e.key==='Enter'){e.preventDefault();commitList()}
      else if(e.key==='Escape'){e.preventDefault();closeOverlay()}
      return
    }
    if(e.key==='Enter'&&e.target.id==='query'){e.preventDefault();tap('searchGo')}
    else if(e.key==='Escape'){e.preventDefault();if(e.target.id==='query')tap('hidekb');else e.target.blur()}
    return
  }
  if(swKey(e.key)){e.preventDefault();return}
  if(e.key==='Escape'){
    if(bare()){showScreen(false);return}
    if(!el('sizes').hidden){openSizes(false);return}
    if(document.body.classList.contains('focusMode')){full();return}
    back();return
  }
  if((e.code==='Space'||e.key==='Enter')&&e.target.closest('button')&&e.target.matches(':focus-visible'))return;
  const q={' ':'play',ArrowRight:'next',ArrowLeft:'prev',ArrowUp:'volup',ArrowDown:'voldown',l:'power'}[e.key.length===1?e.key.toLowerCase():e.key];
  if(q){e.preventDefault();if(e.repeat&&!q.startsWith('vol'))return;onHardware(q);flash(q);return}
  if(e.repeat)return;
  if(e.key==='?')showGuide();
  if(e.key.toLowerCase()==='f')full();
  if(e.key.toLowerCase()==='h'&&!state.off&&!state.locked)goHome();
});
