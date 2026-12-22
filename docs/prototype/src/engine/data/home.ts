/**
 * data/home.ts
 * 由 legacy/index.html 拆分：原行 5192-5222
 */
import { assetUrl } from '@/assets';
import { statsPage } from '@/engine/core/music-model';
import { library } from '@/engine/data/demo-library';

// A home icon is drawn once as a silhouette plus optical layers. No network fonts or icon sheets.
export const lake=assetUrl('art-4237e3f3e3.jpg');
export const homeApps={
 music:['音乐','musicSolid','#fd3651'],audiobook:['听书','books','#ff951c'],clock:['时钟','clock','#354048'],settings:['设置','settings','#8393b0'],
 fileManager:['文件管理','folder','#1789ee']

};
export const musicShort={
 library:['所有歌曲','tracks','#fd3651'],flow:['唱片架','disc','#ff9738'],collections:['歌单','libraryStack','#358bf9'],
 favorites:['我喜欢','heartOn','#f64479'],folders:['文件夹','folder','#ffad32'],search:['搜索','search','#299ac6'],queue:['播放队列','queue','#5e64ca'],
 'smart:recent':['最近播放','recent','#f47722'],hires:['高解析度','hiRes','#2c9779'],statsPage:['听歌统计','low','#2485df'],now:['正在播放','player','#ef4753']
};
export const otherShort={
 eq:['均衡器','sliders','#02b48d'],voicing:['听感调校','wavePro','#db4364'],sleep:['睡眠定时','moon','#7e62e5'],connect:['连接','sources','#28a8e5'],style:['壁纸与图标','brush','#ae6ee2']
};
export const launches={...homeApps,...musicShort,...otherShort};
export const widgets={
 panel:['正在播放',2,'player'],time:['时钟与日期',2,'clock'],later:['接下来',2,'queue'],daily:['听歌统计',2,'low'],
 smallClock:['数字时钟',1,'clock'],nap:['睡眠定时',1,'moon'],love:['我喜欢',1,'heartOn'],cell:['电池',1,'battery']
};
export const factorySlots=['panel',null,'music','audiobook','clock','settings'];
export const itemLabel=k=>widgets[k]?.[0]||launches[k]?.[0]||'空位';
export const itemWidth=k=>widgets[k]?.[1]||1;
export const slotCount=slots=>Math.max(1,Math.ceil(slots.length/6));
export const rowOf=i=>i&~1;
export const slotAt=(slots,i)=>i%2===1&&itemWidth(slots[i-1])===2?i-1:i;
export function trimSlots(slots){
  const list=slots.slice();while(list.length&&!list.at(-1))list.pop();
  for(let i=Math.floor((list.length-1)/6)*6;i>=0;i-=6)if(!list.slice(i,i+6).some(Boolean))list.splice(i,6);
  return list
}
