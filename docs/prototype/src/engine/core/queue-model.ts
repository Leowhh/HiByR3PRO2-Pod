/**
 * core/queue-model.ts
 * 由 legacy/index.html 拆分：原行 7585-7682
 */
import { $, constrain, on, pages } from '@/engine/core/dom';
import { down, up } from '@/engine/core/gestures';
import { cancelBlend, keepPosition } from '@/engine/core/media-deck';
import { isSpoken } from '@/engine/core/music-model';
import { keep } from '@/engine/core/persistence';
import { elapsed, randomize, seek, setTrack, toggle } from '@/engine/core/playback';
import { byId } from '@/engine/data/demo-library';
import { icon } from '@/engine/data/icons';
import { screenScale } from '@/engine/stage/index';
import { cfg, current, scene, state, view } from '@/engine/state/store';
import { button4, chip4, declare, featurePage, footer4, hero4, hint4, line4, mark4, name4, section4 } from '@/engine/ui/extensions';
import { clearToast, cmd, toast } from '@/engine/ui/kit';
import { back } from '@/engine/ui/nav';
import { paint, syncPlay } from '@/engine/ui/render';
import { savePrefs } from '@/engine/core/save';

// Small queues stay self-contained. Large ones reuse the saved order until it changes.
export function checkpoint4(q){
 const memo=state.queueCache4,unchanged=memo&&memo.list===state.list&&memo.base===state.base&&memo.source===state.source&&memo.pins===state.extra&&memo.continuation===state.continuation;
 const key=unchanged?memo.key:(!current().demo||q.list.some(i=>!byId.get(i)?.demo))?'fileResume':'resume';
 if(q.list.length<=500){state.queueCache4=null;keep(key,q);return}
 if(unchanged){keep(key+'.place',{cur:q.cur,pos:q.pos,rev:memo.rev});return}
 q.rev=Date.now().toString(36)+'-'+Math.random().toString(36).slice(2,10);
 if(keep(key,q))state.queueCache4={...q,key}
}
export function validMediaPath4(path){return new TextEncoder().encode(String(path).replaceAll('}','}}')).length<4096}
export function skipFailed4(){
 const tried=state.failed4||=new Set();
 tried.add(state.cur);const token=state.token,ids=state.list,cur=ids.indexOf(state.cur);
 let next;
 for(let i=1;i<ids.length;i++){const id=ids[(cur+i)%ids.length];if(!tried.has(id)&&byId.has(id)){next=id;break}}
 state.playing=false;syncPlay();
 if(!next){state.failed4=null;toast('没有可播放的曲目');return}
 setTimeout(()=>{if(state.token!==token||state.list!==ids||state.playing)return;setTrack(next,true,1);toast('已跳过无法播放的曲目')},80)
}
export function queueWindow4(){
 const q=state.list;
 if(q.length<=500||state.orderEdit||!cfg.random)return q;
 const from=constrain(q.indexOf(state.cur)-150,0,q.length-500);
 return q.slice(from,from+500)
}

export let again4;
export function restartGuard4(key){
 const t=current();if(!keepPosition(t)||!(key==='prev'||key==='next'&&state.list.length===1))return false;
 const sec=elapsed(),now=performance.now();
 if(sec>=30&&sec<t.len-30&&!(again4?.key===key&&again4.id===t.id&&now-again4.at<3000)){
  again4={key,id:t.id,at:now};toast('再按一次从头播放',null,3000);return true
 }
 if(sec<1&&state.list.length>1)return false;
 again4=null;seek(0);if(!state.playing)toggle();clearToast();return true
}

export function removeCurrent4(){
 if(state.list.length<2)return toast('至少保留一首');
 const old={list:state.list,base:state.base,extra:state.extra,played:state.played,continuation:state.continuation};
 const id=state.cur,index=state.list.indexOf(id),position=elapsed(),go=state.playing;
 state.prevRound4=state.forwardRound4=state.continuation=null;
 cancelBlend();
 for(const k of ['list','base','extra','played'])state[k]=old[k].filter(n=>n!==id);
 const target=state.list[index]||state.list[0];
 setTrack(target,go,1);
 toast('已从队列移除',()=>{
  if(state.cur!==target)return;
  Object.assign(state,old);setTrack(id,go,-1);seek(position)
 })
}

// Saved lists never share their writable order with the live playback queue.
export function listChange4(list,next){
 const old=list.ids;list.ids=next;
 if(!savePrefs()){list.ids=old;toast('存储空间不足，歌单未更改');return false}
 return true
}
export function centerEntry4(){
 const elem=$('.page:last-child .selectedEntry4',pages);if(!elem)return;
 const box=elem.closest('.scroll'),a=elem.getBoundingClientRect(),b=box.getBoundingClientRect();
 if(a.top<b.top||a.bottom>b.bottom)box.scrollTop+=(a.top-b.top-b.height*.40)/screenScale
}
export function shiftEntry4(dir){
 const s=scene(),l=s.savedList;if(!l)return;
 const at=s.editRow4||0,next=constrain(at+dir,0,l.ids.length-1);if(at===next||l.ids.length<2){toast(dir>0?'已到末尾':'已到开头');return}
 const order=l.ids.slice();order.splice(next,0,...order.splice(at,1));
 if(!listChange4(l,order))return;
 s.editRow4=next;paint();centerEntry4()
}

on('step',(dir,auto)=>{
 if(!cfg.random||state.list.length<2||isSpoken(current()))return;
 const q=state.list;
 if(dir===1&&q.at(-1)===state.cur){
  state.prevRound4=q;
  const first=state.forwardRound4?.[0]||q[0];state.list=state.forwardRound4||state.cycle||randomize(q,first);
  state.played=[];state.forwardRound4=state.cycle=null;setTrack(first,auto,1);return true
 }
 if(dir===-1&&q[0]===state.cur&&state.prevRound4){
  state.forwardRound4=q;state.list=state.prevRound4;state.prevRound4=null;setTrack(state.list.at(-1),auto,-1);return true
 }
});
on('track',()=>{again4=null});
on('key',k=>{
 if(view()==='listEdit4'&&!state.overlay&&!state.off&&!state.locked&&['prev','next'].includes(k)){
  shiftEntry4(k==='next'?1:-1);return true
 }
});
declare('listEdit4','编辑歌单',['library'],'音乐与歌单','挑选歌曲，用机身上一曲或下一曲移动，立即保存。','handle',()=>{
 const s=scene(),list=s.savedList||=cfg.lists[0];
 if(!list)return featurePage('编辑歌单',hero4('先建一张歌单','从曲库搜索歌曲，或选择正在播放的队列。',button4('makeNamed4','新建歌单','plus','solid'))+section4(line4('seedList4','用当前队列创建',state.list.length+' 首',icon('queue',20))));
 const rows=list.ids;s.editRow4=constrain(s.editRow4||0,0,Math.max(0,rows.length-1));
 const controls=`<div class="orderBar4">${cmd('moveItem4:-1','上移','up',21)}<span>${rows.length?s.editRow4+1:0} / ${rows.length}</span>${cmd('moveItem4:1','下移','down',21)}${cmd('deleteEntry4','移除歌曲','minusCircle',22)}${button4('back','完成')}</div>`;
 return featurePage(list.name,section4(line4('addPicker4','添加歌曲','',chip4('plus',5)))+
  (rows.length?section4(rows.map((id,i)=>{
    const t=byId.get(id);return line4('plSelect4:'+i,t?name4(t):'待重新匹配',t?.artist||'导入文件后修复',mark4(i+1),icon(s.editRow4===i?'tick':'handle',18),s.editRow4===i?'selectedEntry4':'')
  }).join('')):hint4('新歌单还没有内容。点「添加歌曲」开始。')),cmd('addPicker4','添加歌曲','plus',22),'',footer4(controls))
});

