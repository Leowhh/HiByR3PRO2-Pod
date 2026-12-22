/**
 * 唱片架。架上的位置可以是小数，曲库索引始终指向一张真实专辑。
 * 机身、转轮、拖动和定位条共用同一套封套几何。
 */
import { showNow } from '@/engine/core/actions';
import { flashLetter4, focusIndex4, groupCover4, prepareDeck4, showBar4, sortedAlbums4 } from '@/engine/core/album-deck';
import { $, constrain, esc, motion, on, pages } from '@/engine/core/dom';
import { listFor } from '@/engine/core/library';
import { groupScore, groupTracks } from '@/engine/core/music-model';
import { newQueue, setTrack, shuffled } from '@/engine/core/playback';
import { totalTime } from '@/engine/core/prefs-model';
import { savePrefs } from '@/engine/core/save';
import { byId } from '@/engine/data/demo-library';
import { icon } from '@/engine/data/icons';
import { empty } from '@/engine/screens/library';
import { cfg, scene, state, view } from '@/engine/state/store';
import { cmd } from '@/engine/ui/kit';
import { navigate } from '@/engine/ui/nav';
import { paint } from '@/engine/ui/render';
import { mini, topbar } from '@/engine/ui/screen-chrome';

export function albumsInOrder(){return sortedAlbums4(groupTracks('albums',listFor('albums')))}
export function flowIndex(v){
  const count=state.groupItems.length;
  return count?((v%count)+count)%count:0
}
const flowDecks=new WeakMap();
const flowPitch=()=>cfg.flowStyle?184:96;
const flowArtist=g=>{
  const t=byId.get(g.tracks[0]);
  return g.extra4||g.act?'':t?.albumArtist||t?.artist||''
};
const flowAlbum=g=>!g.act&&!g.extra4&&g.tracks.length;
const flowDice=`<svg width="23" height="23" viewBox="0 0 24 24" fill="none" aria-hidden="true">
 <g transform="rotate(-12 12 12)"><rect x="3" y="3" width="18" height="18" rx="4.5" stroke="currentColor" stroke-width="1.8"/>
 <path stroke="currentColor" stroke-width="3" stroke-linecap="round" d="M8 8h.01M16 8h.01M12 12h.01M8 16h.01M16 16h.01"/></g></svg>`;

export function pageFlow(sc){
  const groups=state.groupItems=prepareDeck4();
  if(!groups.length)return topbar('唱片架')+empty('disc','暂无专辑','请导入本地音乐或在设置中显示示例曲库。','manage','管理音乐');
  if(sc.focus||sc.focusKey4||sc.idx==null)sc.idx=focusIndex4(sc);
  sc.idx=flowIndex(sc.idx);
  const one=groups.length===1;
  return `${topbar(sc.artist4?.name||sc.title4||(sc.rated4?'已评专辑':'唱片架'),cmd('flowSort','排序','sort',21))}
    <div class="flipArea" data-touch="flow" role="group" aria-label="横滑翻唱片，轻点中央封面查看曲目"><div class="flowCards"></div></div>
    <div class="flowTitle">${one?'<span></span>':cmd('flowprev','上一张','back',18)}
      <button data-act="flowopen" class="flowName"></button>
      ${one?'<span></span>':cmd('flownext','下一张','right',18)}</div>
    <div class="flowRail">
      ${!one&&cfg.flowGauge?`<input type="range" min="0" max="${groups.length-1}" data-flowbar aria-label="唱片架位置" class="flowPos">`:''}
      <span class="flowCount" style="min-width:${2*String(groups.length).length+2}ch"></span>
    </div>
    <div class="flowBtm">
      ${groups.filter(flowAlbum).length>1?`<button data-act="flowDraw" aria-label="随机抽唱片" title="随机抽唱片">${flowDice}</button>`:'<span></span>'}
      <button class="flowPlay" data-act="flowPlay">${icon('play',15)}播放专辑</button>
      ${cmd('flowOpts','专辑选项','more',21)}
    </div>${mini()}`
}

// The reflection is in jacket space, so the lower edge stays joined even mid-turn.
function flowCard(deck,i,g,k){
  const button=document.createElement('button'),cover=groupCover4(g,k);
  button.className='recordCard';
  button.dataset.offset=i;
  button.setAttribute('aria-label',g.name);
  button.innerHTML=`<div class="flowCase" aria-hidden="true">${cover}${cover}
    <div class="flowSpine">${g.extra4?'':cover}<span>${esc(g.name)}<i>${esc(flowArtist(g))}</i></span></div></div>`;
  deck.append(button);
  return button
}

function flowFrame(n,rail,at,fast=false){
  const groups=state.groupItems,count=groups.length;
  if(!count)return;
  const center=Math.round(at),k=flowIndex(center),g=groups[k];
  // The outer two covers share the boundary during a turn. Retire each only
  // once it has disappeared behind the edge of the screen.
  const radius=cfg.flowStyle?2:4;
  const extent=rail.loop?Math.min(radius,(count+1)/2):radius;
  rail.at=at;
  const first=Math.max(Math.floor(at-extent)+1,rail.loop?-Infinity:0);
  const last=Math.min(Math.ceil(at+extent)-1,rail.loop?Infinity:count-1);
  for(const [i,card] of rail.cards){
    if(i<first||i>last){card.remove();rail.cards.delete(i)}
  }
  for(let i=first;i<=last;i++){
    const index=flowIndex(i),album=groups[index];
    let card=rail.cards.get(i);
    if(!card){card=flowCard(rail.deck,i,album,index);rail.cards.set(i,card)}
    const d=i-at,a=Math.abs(d),sign=Math.sign(d),front=i===center;
    // Only the two jackets crossing the middle turn. The rest stand parallel.
    // Match the finger at centre (96px/album), then join the 28px side spacing
    // without a velocity jump: at u=1, d(96u - 8.5u⁸)/du = 28.
    const u=Math.min(a,1),turn=u*u*(3-2*u),behind=a-u;
    const x=cfg.flowStyle?d*flowPitch():sign*(flowPitch()*u-8.5*u**8+28*behind);
    const angle=cfg.flowStyle?0:-sign*69*turn;
    const scale=cfg.flowStyle?1.1-.15*turn:1-.22*turn-.032*behind;
    const opacity=constrain((extent-a)*(extent<radius?1:2),0,1);
    card.style.transform=`translate3d(${x}px,0,0)`;
    card.style.zIndex=String(1000-Math.round(a*100));
    card.style.opacity=String(opacity);
    card.firstElementChild.style.transform=`perspective(340px) scale(${scale}) rotateY(${angle}deg)`;
    card.style.setProperty('--shade',String(.11*turn+.15*behind));
    card.style.setProperty('--shine',50+angle*.75+'%');
    // Flatten the two bound corners before the spine rotates into view.
    card.style.setProperty('--fold',5*Math.max(0,1-Math.abs(angle)/12)+'px');
    card.classList.toggle('leftCase',d<0);
    if(card.getAttribute('aria-current')!==String(front)){
      card.dataset.act=front?'flowopen':'flowFace:'+i;
      card.tabIndex=front?0:-1;
      card.setAttribute('aria-current',String(front))
    }
  }
  if(rail.current===k)return;
  rail.current=k;
  if(rail.scrubbing||fast||$('.flowLetter4.quickInitial',n))flashLetter4(k,true,rail.scrubbing);
  const details=[flowArtist(g),g.tracks.length+' 首',cfg.flowLength&&totalTime(g.tracks),
    cfg.flowRating&&!g.act&&'★ '+(groupScore(g)||'–')].filter(Boolean).join(' · ');
  const label=$('.flowName',n);
  label.dataset.act=g.act||'flowopen';
  label.innerHTML=`<strong class="oneLine">${esc(g.name)}</strong><small class="oneLine">${esc(details)}</small>`;
  $('.flowCount',n).textContent=(k+1)+' / '+count;
  const gauge=rail.gauge;
  if(gauge){
    if(!rail.scrubbing)setFlowGauge(gauge,k);
    gauge.setAttribute('aria-valuetext',(k+1)+' / '+count+' '+g.name);
    showBar4(n)
  }
}

function setFlowGauge(gauge,value){
  gauge.value=value;
  gauge.style.setProperty('--spot',(100*value/+gauge.max)+'%')
}

function bindFlowGauge(n,rail){
  const gauge=rail.gauge;
  if(!gauge)return;
  const live=()=>n.isConnected&&pages.lastElementChild===n&&view()==='flow';
  gauge.onpointerdown=e=>{
    if(!live()||!e.isPrimary||e.button!==0||rail.scrubbing)return;
    cancelAnimationFrame(rail.frame);rail.frame=0;
    // A looping shelf may be several revolutions from the bounded slider.
    const origin=rail.current;
    rail.at+=origin-Math.round(rail.at);
    rail.scrubbing=true;
    gauge.step='any';
    flashLetter4(origin,true,true);
    const ends=['pointerup','pointercancel','blur'];
    const finish=event=>{
      if(event.type!=='blur'&&event.pointerId!==e.pointerId)return;
      for(const type of ends)window.removeEventListener(type,finish);
      rail.scrubbing=false;
      const cancel=event.type!=='pointerup';
      const target=cancel?origin:Math.round(+gauge.value);
      gauge.step='1';
      if(!live())return;
      setFlowGauge(gauge,target);
      if(cancel)$('.flowLetter4',n)?.remove();
      else flashLetter4(rail.current,true);
      snapFlow(n,rail,target)
    };
    for(const type of ends)window.addEventListener(type,finish)
  };
  gauge.oninput=()=>{
    if(!live())return;
    const at=+gauge.value,k=Math.round(at);
    if(!rail.scrubbing){
      // Native keyboard and accessibility commands advance one whole album.
      flashLetter4(rail.current,true);
      snapFlow(n,rail,k);return
    }
    rail.target=scene()['idx']=k;
    // Keep the native thumb in control between albums, including on reversal.
    gauge.style.setProperty('--spot',(100*at/+gauge.max)+'%');
    flowFrame(n,rail,motion.matches?k:at)
  }
}

function settleFlow(n,rail,target,animate,{finish=null,velocity=0}={}){
  cancelAnimationFrame(rail.frame);
  rail.frame=0;
  rail.target=target;
  const from=rail.at,distance=Math.abs(target-from);
  const fast=cfg.fastFlow&&distance>=1.5&&Math.abs(velocity)*110>=2;
  if(!animate||motion.matches||distance>7||!distance){
    flowFrame(n,rail,target,fast);finish?.();return
  }
  const start=performance.now(),duration=finish?720:190+Math.min(distance,5)*48;
  // Carry the release velocity into the snap. Limit the slope so that a short
  // flick cannot overshoot the chosen album or reverse on the last frame.
  const slope=constrain(velocity*duration/(target-from),0,3);
  function frame(now){
    rail.frame=0;
    if(!n.isConnected||pages.lastElementChild!==n||view()!=='flow')return;
    const t=constrain((now-start)/duration,0,1);
    const progress=t*t*(3-2*t)+slope*t*(1-t)**2;
    flowFrame(n,rail,from+(target-from)*progress,fast);
    if(t<1)rail.frame=requestAnimationFrame(frame);
    else if(!state.overlay&&!state.locked)finish?.()
  }
  rail.frame=requestAnimationFrame(frame)
}

export function positionFlow(n,delta=0,transition=false){
  const deck=$('.flowCards',n),sc=scene(),idx=sc['idx'];
  if(!deck||!Number.isInteger(idx)||!state.groupItems.length)return;
  let rail=flowDecks.get(n);
  if(!rail){
    rail={deck,gauge:$('[data-flowbar]',n),cards:new Map(),at:idx,loop:!sc['artist4']&&!sc['asGuest4']&&state.groupItems.length>2};
    flowDecks.set(n,rail);
    bindFlowGauge(n,rail)
  }
  settleFlow(n,rail,idx+delta,transition)
}

function snapFlow(n,rail,to,velocity=0){
  if(!rail||view()!=='flow'||!state.groupItems.length)return;
  const target=rail.loop?to:constrain(to,0,state.groupItems.length-1);
  scene()['idx']=flowIndex(target);
  settleFlow(n,rail,target,true,{velocity})
}
export function beginFlow(g){
  const rail=flowDecks.get(g.front);
  if(!rail)return;
  g.front.querySelector('.flowLetter4')?.remove();
  g.flowStart=rail.at;
  if(rail.frame){
    // A touch catches the actually painted pose. Lifting without a drag only settles it.
    cancelAnimationFrame(rail.frame);rail.frame=0;
    g.flowInterrupted=true;g.stopped=true;
    rail.target=Math.round(rail.at);
    scene()['idx']=flowIndex(rail.target)
  }
}
export function moveFlow(g,dx){
  const rail=flowDecks.get(g.front);
  if(!rail||view()!=='flow'||!g.front.isConnected)return;
  cancelAnimationFrame(rail.frame);rail.frame=0;
  const travel=-dx/flowPitch();
  let at=g.flowStart+travel;
  if(!rail.loop){
    const bound=constrain(at,0,state.groupItems.length-1);
    at=bound+Math.tanh(at-bound)*.26
  }
  const distance=Math.abs(at-g.flowStart);
  flowFrame(g.front,rail,at,cfg.fastFlow&&distance>1.5&&performance.now()-g.start<distance*140)
}
export function endFlow(g,vx,valid=true){
  const rail=flowDecks.get(g.front);
  if(!rail||!g.front.isConnected)return;
  const velocity=valid?-vx/flowPitch():0;
  const extra=cfg.fastFlow?constrain(velocity*110,-5,5):0;
  const release=valid?Math.round(rail.at+extra):rail.target;
  if(!valid)g.front.querySelector('.flowLetter4')?.remove();
  snapFlow(g.front,rail,release,velocity)
}
export function shiftFlow(steps){
  const n=pages.lastElementChild,rail=flowDecks.get(n);
  if(rail)snapFlow(n,rail,rail.target+steps)
}

// The dice draw is a preview. Only an explicit play command changes the queue.
function flowPool(groups){
  const seen=new Set();
  return groups.filter(g=>{
    if(!flowAlbum(g)||seen.has(g.key))return false;
    seen.add(g.key);return true
  })
}
export function pageFlowSet(sc){
  const pool=state.groupItems=flowPool(prepareDeck4());
  const lookup=new Map(pool.map(g=>[g.key,g]));
  const picked=(sc.picks||[]).map(key=>lookup.get(key)).filter(Boolean);
  if(!picked.length)return topbar('随心听')+empty('disc','暂无专辑','请返回唱片架重新选择。','back','返回');
  sc.picks=picked.map(g=>g.key);
  const songs=picked.flatMap(g=>g.tracks);
  return `${topbar('随心听',cmd('flowDeal','重新抽取','shuffle',20))}
    <div class="flowPicks">${picked.map((g,i)=>`<div class="flowPick" style="--slot:${i};--offset:${(picked.length-1)/2-i}">
      <button data-act="flowInspect:${i}" aria-label="${esc(g.name)}">${groupCover4(g)}
        <strong class="oneLine">${esc(g.name)}</strong><small class="oneLine">${esc(flowArtist(g))}</small></button>
      ${pool.length>picked.length?`<button data-act="flowSwap:${i}" aria-label="换掉${esc(g.name)}">${icon('repeat',14)}换一张</button>`:''}
    </div>`).join('')}</div>
    <div class="flowSummary">${picked.length} 张专辑 · ${songs.length} 首 · ${totalTime(songs)}</div>
    <div class="flowBtm"><button class="flowPlay" data-act="flowSetPlay">${icon('play',15)}播放全部</button></div>
    ${mini()}`
}
function flowAction(sc,key,arg){
  if(sc.id==='flow'&&['flowPlay','flowopen','flowOpts','flowSort'].includes(key)){
    const rail=flowDecks.get(pages.lastElementChild);
    if(rail?.frame){
      // Actions always belong to the visible title, even while the deck is coasting.
      cancelAnimationFrame(rail.frame);rail.frame=0;
      sc.idx=rail.current;
      settleFlow(pages.lastElementChild,rail,Math.round(rail.at),false)
    }
  }
  if(view()==='flow'&&key==='flowFace'){
    const n=pages.lastElementChild;
    snapFlow(n,flowDecks.get(n),Number(arg));return true
  }
  if(view()==='flow'&&key==='flowDraw'){
    const {artist4,asGuest4,rated4}=sc;
    const picks=shuffled(flowPool(state.groupItems)).slice(0,3).map(g=>g.key);
    const deal=()=>navigate('flowSet',{artist4,asGuest4,rated4,picks},'fade');
    const n=pages.lastElementChild,rail=flowDecks.get(n);
    if(!rail||motion.matches||!rail.loop){deal();return true}
    const first=state.groupItems.findIndex(g=>g.key===picks[0]);
    const start=Math.round(rail.at),offset=flowIndex(first-start);
    // Shortest spin to a real pick. The front album folds into the first slot.
    const steps=offset>state.groupItems.length/2?offset-state.groupItems.length:offset;
    if(Math.abs(steps)>6){deal();return true}
    settleFlow(n,rail,start+steps,true,{finish:deal});return true
  }
  if(sc.id!=='flowSet'||!sc.picks||!key.startsWith('flow'))return;
  const pool=state.groupItems,selected=sc.picks.map(key=>pool.find(g=>g.key===key)).filter(Boolean);
  if(key==='flowInspect'&&selected[arg]){
    navigate('group',{info:selected[arg],turned4:true});return true
  }
  if(key==='flowSwap'){
    const spare=pool.filter(g=>!sc.picks.includes(g.key));
    if(spare.length&&selected[arg]){
      sc.picks[arg]=spare[Math.floor(Math.random()*spare.length)].key;
      paint();
      const row=pages.lastElementChild.querySelector('.flowPicks');
      row.classList.add('replacing');row.children[arg].classList.add('incoming')
    }
    return true
  }
  if(key==='flowDeal'){
    sc.picks=shuffled(pool).slice(0,3).map(g=>g.key);paint();return true
  }
  if(key==='flowSetPlay'&&selected.length){
    const ids=selected.flatMap(g=>g.tracks);
    cfg.random=false;savePrefs();newQueue(ids,'随心听');setTrack(ids[0],true);showNow();return true
  }
}
on('action',(key,arg)=>flowAction(scene(),key,arg));
