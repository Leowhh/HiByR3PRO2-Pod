/**
 * core/ratings.ts
 * 由 legacy/index.html 拆分：原行 7938-7959
 */
import { validatedCopy } from '@/engine/core/data-port';
import { $ } from '@/engine/core/dom';

// One-way compatibility for old ratings backups. The only writer now is the full personal backup.
export function ratingData4(text){
 const lines=text.trim().split(/\r?\n/),[key,version,card]=lines.shift().split('\t');
 if(key!=='#R3-Ratings'||!['1','2'].includes(version)||!card||card.length>120||lines.length>65000)throw Error('format');
 const songs=new Map(),groups=new Map(),liked=new Set();
 for(const line of lines){
  const [kind,x,num,like]=line.split('\t'),name=decodeURIComponent(x||'');
  if(!name||!['song','group'].includes(kind)||!/^[0-5]$/.test(num)||!Number.isInteger(+num)||+num<0||+num>5||name.length>1500||Object.hasOwn(Object.prototype,name))throw Error('value');
  if(kind==='song'){
   if(!/^[A-Za-z0-9_.:-]+$/.test(name)||!['0','1','',undefined].includes(like))throw Error('id');
   songs.set(name,+num);if(like==='1')liked.add(name)
  }else if(name.includes('|'))groups.set(name,+num);else throw Error('group')
 }
 return {songs,groups,liked,version,card}
}
export function legacyRatings5(text){
 const {songs,groups,liked}=ratingData4(text);
 const positive=rows=>Object.fromEntries([...rows].filter(([,v])=>v>0));
 return validatedCopy({format:'R3-listening/1',favorites:[...liked],lists:[],ratings:positive(songs),entityRatings:positive(groups)})
}


