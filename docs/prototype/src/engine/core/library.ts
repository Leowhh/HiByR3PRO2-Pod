import { hasChinese4, libraryRows4 } from '@/engine/core/library-nav';
import { cfg, state } from '@/engine/state/store';
/**
 * core/library.ts
 * 由 legacy/index.html 拆分：原行 3679-3706
 */

// Library results always carry their playback scope. Navigation saves each list's scroll position.
export const tabs={songs:'歌曲',albums:'专辑',artists:'歌手',folders:'文件夹',collections:'歌单'};
export const sorts=['标题','歌手','专辑','文件名'];
export const sortCN=new Intl.Collator('zh-Hans-CN-u-co-pinyin',{sensitivity:'base',numeric:true});
export const pyText=x=>String(x||'').toLowerCase().replace(/[\s.,'’·\-_/]+/g,'');
export const pyHead=x=>x.split(/\s+/).map(t=>t[0]).join('');
export function keyFor(t,type){
  if(type==='artists')return cfg.nameRule&&t.albumArtist?t.albumArtist:hasChinese4()?t.py||t.artist:t.artist;
  if(type==='albums')return hasChinese4()?t.ap||t.album:t.album;
  if(type==='folders')return t.folder;
  return [hasChinese4()&&t.tp||t.title,hasChinese4()&&t.py||t.artist,hasChinese4()&&t.ap||t.album,t.path.split('/').pop()][cfg.sort];
}
export function initial(s){
  const x=String(s).trim()[0]||'#';
  if(/[A-Za-z]/.test(x))return x.toUpperCase();
  if(!hasChinese4()||!/[\u3400-\u9fff]/.test(x))return '#';
  const boundaries='阿八嚓哒妸发旮铪击喀垃妈拿噢趴七然撒他挖昔压匝',abc='ABCDEFGHJKLMNOPQRSTWXYZ';
  for(let i=abc.length-1;i>=0;i--)if(sortCN.compare(x,boundaries[i])>=0)return abc[i];
  return '#';
}
export function orderCmp(a,b){return (a==='#'?1:0)-(b==='#'?1:0)||sortCN.compare(a,b)}
export function listFor(tab){
  return libraryRows4(tab)
}
export function chooseScope(ids){
  state.filtered=ids.slice();
  return ids;
}
