/**
 * core/persistence.ts
 * 由 legacy/index.html 拆分：原行 3054-3064
 */
import { assetUrl } from '@/assets';
import { screen } from '@/engine/core/dom';
import { byId } from '@/engine/data/demo-library';

export const coverSheet=assetUrl('art-abfefbc269.jpg');

export const appKey='r3.n7.listen.rev7';
export const oldAppKey5=(()=>{try{if(localStorage.getItem('r3.n7.listen.pro2.prefs'))return 'r3.n7.listen.pro2';if(localStorage.getItem('r3.n7.listen.v5.prefs'))return 'r3.n7.listen.v5'}catch{}return 'r3.n7.listen.v3'})();
export const migrate5=(()=>{try{return !localStorage.getItem(appKey+'.initialized')&&!!localStorage.getItem(oldAppKey5+'.prefs')}catch{return false}})();
export function recall(k,def=null){try{return JSON.parse(localStorage.getItem(appKey+'.'+k)??(migrate5?localStorage.getItem(oldAppKey5+'.'+k):null)??'null')??def}catch{return def}}
export function keep(k,value){try{localStorage.setItem(appKey+'.'+k,JSON.stringify(value));return true}catch{return false}}
export const pref=recall('prefs',{});
export function restored4(key){const q=recall(key),p=recall(key+'.place');return q?.rev&&q.rev===p?.rev&&q.list.includes(p.cur)?{...q,...p}:q}
export const saved=pref.resumeMode===0?null:restored4('resume');
export const resume=saved&&byId.has(saved.cur)&&saved.list?.includes(saved.cur)&&saved.list.every(i=>byId.has(i))?saved:null;

screen.style.setProperty('--sheet','url('+coverSheet+')');

