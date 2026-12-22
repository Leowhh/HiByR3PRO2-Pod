/**
 * core/typing.ts
 * 由 legacy/index.html 拆分：原行 9009-9175
 */
import { tap } from '@/engine/core/actions';
import { signalUse } from '@/engine/core/device-tick';
import { $, el, esc, layer, on, pages, screen } from '@/engine/core/dom';
import { pyHead, pyText } from '@/engine/core/library';
import { inLibrary4 } from '@/engine/core/scan';
import { library } from '@/engine/data/demo-library';
import { icon } from '@/engine/data/icons';
import { field } from '@/engine/data/options';
import { readings, syllables } from '@/engine/data/syllables';
import { rail, row } from '@/engine/screens/library';
import { fullKeyboard4, renderResults } from '@/engine/screens/search';
import { full } from '@/engine/stage/index';
import { entries } from '@/engine/ui/guide';
import { cmd, toast } from '@/engine/ui/kit';

// Input is applied to the same native text field, so hardware typing and selection still work.
export const typing4={owner:null,page:'',shift:false,spell:'',last:'',time:0,cycle:0,handled:false,batch:0,choices:[]};
export function clearTyping4(){
 Object.assign(typing4,{last:'',time:0,cycle:0,spell:'',choices:[],batch:0})
}
export function selectKeys4(owner){
 const s=typing4;
 if(s.owner!==owner){
  clearTyping4();s.owner=owner;s.shift=false;
  s.page=owner==='query'?'pad':'py';
 }
}
export function spellChoices4(input){
 const s=input.toLowerCase().replace(/[^a-z]/g,'');if(!s)return [];
 const choices=new Set();
 for(const t of library){
  for(const [text,py] of [[t.artist,t.py],[t.title,t.tp],[t.album,t.ap]]){
   if(!py||!/[\u3400-\u9fff]/.test(text))continue;
   const word=text.replace(/[^\u3400-\u9fff]/g,'');
   const p=[...word].map(ch=>readings.get(ch)?.[0]||'');
   if([p.join(''),p.map(v=>v[0]).join(''),pyText(py),pyHead(py)].some(q=>q&&q.startsWith(s)))choices.add(word)
  }
  if(choices.size>=14)break
 }
 for(const ch of syllables[s]||'')choices.add(ch);
 if(!syllables[s])for(const [py,chars] of Object.entries(syllables)){
  if(py.startsWith(s))for(const ch of chars.slice(0,2))choices.add(ch)
 }
 return [...choices]
}
export function keyFace4(cmd,label,cls=''){return `<button type="button" data-k4="${esc(cmd)}" class="${cls}">${esc(label)}</button>`}
// All phone layouts share the physical 1–9 map. A key always stays in the same column,
// including in a playlist or preset name. The action rail never occupies a digit slot.
export const dialLetters4=['','','abc','def','ghi','jkl','mno','pqrs','tuv','wxyz'];
export const phoneDigits4=new Map(dialLetters4.flatMap((letters,n)=>[...letters].map(letter=>[letter,String(n)])));
export function phoneKey(str){
 return String(str||'').toLowerCase().replace(/[^a-z0-9]/g,'').replace(/[a-z]/g,c=>phoneDigits4.get(c))
}
export function phonePad4(p,query){
 const direct=p==='pad',num=p==='num',py=p==='py',english=p==='abc'||p==='ABC',upper=p==='ABC';
 const alt=(op,label,cls='keyAlt4')=>`<button type="button" data-native data-k4="${op}" class="${cls}">${label}</button>`;
 const rail=[
  `<button type="button" data-native data-k4="delete" class="keyAlt4" aria-label="退格">${icon('erase',21)}</button>`,
  direct?alt('page:py','拼音'):english?alt('page:'+(upper?'abc':'ABC'),upper?'小写':'大写'):alt('page:abc','abc'),
  direct?alt('hide','收起'):num?alt('page:py','拼音'):alt('page:num','123'),
  alt('done',query?'搜索':'完成','keyGo4')
 ];
 function digit(n){
  const group=dialLetters4[n],letters=num?'':(upper||direct?group.toUpperCase():group);
  const label=letters?n+' '+letters:String(n);
  const action=direct?`data-act="type:${n}"`:`data-native data-k4="${group&&!num?'multi:'+group:'insert:'+n}"`;
  return `<button type="button" class="phoneDigit4" data-digit="${n}" ${action} aria-label="${label}"><b>${n}</b>${letters?`<span>${letters}</span>`:''}</button>`
 }
 const rows=[1,4,7].map((n,i)=>digit(n)+digit(n+1)+digit(n+2)+rail[i]);
 const last=(direct?alt('page:full','全键'):alt('page:sym','符号'))+digit(0)+(num?alt('insert:.','.','keyDot4'):alt('space','空格'))+rail[3];
 const s=typing4;
 let strip='';
 if(py){
  s.choices=spellChoices4(s.spell);
  const list=s.choices.slice(s.batch,s.batch+4);
  const offered=list.map((v,i)=>keyFace4('select:'+i,v)).join('')+(s.choices.length>4?alt('more','›','more4'):'');
  const description=(query?alt('page:pad','九键','phoneme4'):'')+'<small>连续轻点同一键切换字母</small>';
  strip=`<div class="spell4" data-native>${s.spell?keyFace4('raw',s.spell,'phoneme4')+offered:description}</div>`
 }else if(english){
  strip=`<div class="spell4" data-native>${alt('page:py','拼音','phoneme4')}<small>${upper?'英文大写':'英文小写'}</small>${query?alt('page:full','全键','phoneme4'):''}</div>`
 }
 return `<div class="keysBig4 phonePad4 ${direct?'pad9':num?'digits4':'letters4'}" data-mode="${p}">${strip}<div class="dialGrid4">${rows.join('')+last}</div></div>`
}
export function bigKeys4(){
 const s=typing4,p=s.page,query=s.owner==='query',key=keyFace4;
 if(p!=='sym')return phonePad4(p,query);
 const symbols=s.shift?['，','。','（','）','【','】','《','》','、','「','」','…','：','；','！','？','〜','·']:['?','%','+','*','/','!','&',':',';',',','#','=','@','_','-','(',')','~'];
 const a=symbols.map(c=>key('insert:'+c,c));
 const row=v=>`<div class="keysRow4">${v.join('')}</div>`;
 const bottom=[key('page:abc','abc','keyAlt4'),key('symbol',s.shift?'半角':'全角','keyAlt4'),key('insert:.','.'),key('delete','⌫','keyAlt4'),key('done',query?'搜索':'完成','keyGo4')];
 return `<div class="keysBig4" data-native>${row(a.slice(0,6))+row(a.slice(6,12))+row(a.slice(12))+row(bottom)}</div>`
}
export function keyboard(){
 selectKeys4('query');
 return typing4.page==='full'?fullKeyboard4():bigKeys4()
}
export function attachKeyboard4(){
 const field=el('form4')||el('playlistName');if(!field)return;
 typing4.owner=null;selectKeys4(field.id);field.inputMode='none';
 const host=field.closest('.tray');if(!host)return;
 host.classList.add('keyEntry4');host.insertAdjacentHTML('beforeend',bigKeys4())
}
export function insertKey4(n,text,erase=false){
 let a=n.selectionStart??n.value.length,b=n.selectionEnd??a;
 if(erase&&a===b&&a)a-=[...n.value.slice(0,a)].at(-1)?.length||1;
 if(n.maxLength>=0&&n.value.length-(b-a)+text.length>n.maxLength){toast('已到字数上限');return}
 n.setRangeText(text,a,b,'end');typing4.handled=true;
 n.dispatchEvent(new Event('input',{bubbles:true}));typing4.handled=false
}
export function pressKey4(k){
 const i=k.indexOf(':'),op=i<0?k:k.slice(0,i),arg=k.slice(i+1),s=typing4;
 const field=el(s.owner);if(!field)return;
 const query=s.owner==='query',node=query?pages.lastElementChild:layer,old=$('.keysBig4,.keyboard',node);
 signalUse();
 function textIn(v,erase=false){insertKey4(field,v,erase)}
 if(op!=='multi')s.last='';
 if(op==='page'){
  if(s.spell)textIn(s.spell);clearTyping4();s.page=arg;
  s.shift=false
 }
 else if(op==='hide'){clearTyping4();return tap('hidekb')}
 else if(op==='done'){
  if(s.spell)textIn(s.choices[s.batch]||s.spell);
  clearTyping4();return tap(query?'searchGo':field.id==='form4'?'submit4':'listSubmit')
 }
 else if(op==='symbol')s.shift=!s.shift;
 else if(op==='delete'){
  if(s.spell)s.spell=s.spell.slice(0,-1);else textIn('',true);s.batch=0
 }
 else if(op==='insert'){
  // A literal 1 or 0 must never act as a candidate index or disappear into the syllable.
  textIn(s.spell+arg);clearTyping4()
 }
 else if(op==='more')s.batch=s.batch+4>=s.choices.length?0:s.batch+4;
 else if(op==='raw'||op==='select'||op==='space'){
  const v=op==='raw'?s.spell:op==='select'?s.choices[s.batch+ +arg]:s.spell?s.choices[s.batch]||s.spell:' ';
  textIn(v||'');clearTyping4()
 }else if(op==='multi'){
  const group=s.page==='ABC'?arg.toUpperCase():arg,at=performance.now(),repeat=s.last===group&&at-s.time<720;
  s.cycle=repeat?(s.cycle+1)%group.length:0;
  const c=group[s.cycle];
  if(s.page==='py'&&/[a-z]/.test(c)){
   if(repeat)s.spell=s.spell.slice(0,-1);
   if(s.spell.length<22)s.spell+=c;s.batch=0
  }else{
   if(s.spell){textIn(s.spell);s.spell=''}
   textIn(c,repeat)
  }
  s.time=at;s.last=group
 }
 if(old?.isConnected&&(op==='page'||op==='symbol'||s.page==='py'))old.outerHTML=query?keyboard():bigKeys4();
 if(query&&op==='page')renderResults();
 field.focus({preventScroll:true})
}
// Keep native cursor edits and on-screen multi-tap composition in sync.
export function cancelComposition4(field){
 if(typing4.handled||typing4.owner!==field?.id)return;
 const composing=!!typing4.spell;clearTyping4();
 if(composing){
  const panel=$('.keysBig4',field.id==='query'?pages.lastElementChild:layer);
  if(panel)panel.outerHTML=bigKeys4()
 }
}

export function searchHelp4(){
 const mixed=typing4.page==='pad',py=typing4.page==='py';
 if(typing4.page==='num')return '输入歌曲、专辑或歌手名字里的数字。';
 const help=mixed?'输入数字，或按拼音首字母搜索':py?'点候选字输入，也可以直接搜索拼音。':'输入歌曲、专辑或歌手的名字。';
 if(!mixed||!library.some(t=>inLibrary4(t)&&t.artist?.includes('邓紫棋')))return help;
 return `${help}<button data-act="tryquery:397" class="phoneExample4" aria-label="用 397 搜索邓紫棋"><i>3</i><i>9</i><i>7</i><span>邓紫棋</span>${icon('right',15)}</button>`
}

screen.addEventListener('input',e=>cancelComposition4(e.target),true);
screen.addEventListener('pointerdown',e=>{
 if(e.target.closest('[data-k4]'))e.preventDefault();
 else if(e.target.matches('#form4,#query,#playlistName'))typing4.last=''
},true);
screen.addEventListener('click',e=>{
 const b=e.target.closest('[data-k4]');if(!b)return;
 e.preventDefault();e.stopImmediatePropagation();pressKey4(b.dataset.k4)
},true);
on('leave',()=>{typing4.owner=null;clearTyping4()});

