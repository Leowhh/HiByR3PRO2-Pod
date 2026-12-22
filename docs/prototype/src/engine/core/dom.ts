/**
 * core/dom.ts
 * 由 legacy/index.html 拆分：原行 3040-3053
 *
 * 引擎运行时是单一作用域（见 vite.config.ts 的 engineRuntime），
 * 这里保留 import 只为类型检查与阅读。
 */
import { displayClock4 } from '@/engine/data/timezones';

export const listeners=new Map();
export function on(name,fn){if(!listeners.has(name))listeners.set(name,[]);listeners.get(name).push(fn)}
export function fire(name,...args){for(const fn of listeners.get(name)||[])if(fn(...args)===true)return true;return false}
export const $=(q,where=document)=>where.querySelector(q), $$=(q,where=document)=>[...where.querySelectorAll(q)];
export const el=id=>document.getElementById(id);
export const screen=el('screen'), pages=el('pages'),layer=el('layer'),statusBar=el('status');
export const constrain=(n,mi,ma)=>Math.max(mi,Math.min(n,ma));
export const pad=n=>String(n).padStart(2,'0');
export const mmss=sec=>{let n=Math.floor(Math.max(0,Number(sec)||0));return (n>=3600?Math.floor(n/3600)+':'+pad(Math.floor(n/60)%60):Math.floor(n/60))+':'+pad(n%60)};
export const shortTime=(d=displayClock4())=>pad(d.getHours())+':'+pad(d.getMinutes());
export const esc=s=>String(s??'').replace(/[&<>"']/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
export const fmtHz=rate=>rate?+(rate/1000).toFixed(2)+' kHz':'—';
export const motion=window.matchMedia('(prefers-reduced-motion: reduce)');
export const easing='cubic-bezier(.18,.76,.24,1)';
// iOS 式运动 token。进场用减速曲线，退场用加速曲线；
// 手势跟手阶段一律不用缓动，只在松手后套用这些曲线。
export const curves={
 standard:'cubic-bezier(.32,.72,0,1)',
 emphasized:'cubic-bezier(.22,1,.36,1)',
 exit:'cubic-bezier(.4,0,1,1)'
};
export const durations={quick:180,standard:270,slow:360};
